// Insanity custom IR — LLVM lowering backend.
//
// Faithful C++ port of compiler/src/codegen.rs. Lowering decisions here must
// reproduce the inkwell backend exactly (bool stored as i32, int literals
// emitted as i64, constant folding of `if true` -> `br i1 true`, etc.).
#include "insanity_ir/llvm_backend.h"

#include "llvm/IR/BasicBlock.h"
#include "llvm/IR/ConstantFold.h"
#include "llvm/IR/Constants.h"
#include "llvm/IR/DataLayout.h"
#include "llvm/IR/DerivedTypes.h"
#include "llvm/IR/Function.h"
#include "llvm/IR/InlineAsm.h"
#include "llvm/IR/IRBuilder.h"
#include "llvm/IR/LLVMContext.h"
#include "llvm/IR/LegacyPassManager.h"
#include "llvm/IR/Module.h"
#include "llvm/IR/Verifier.h"
#include "llvm/MC/TargetRegistry.h"
#include "llvm/Support/FileSystem.h"
#include "llvm/Support/TargetSelect.h"
#include "llvm/Support/raw_ostream.h"
#include "llvm/Target/TargetMachine.h"
#include "llvm/TargetParser/Host.h"

#include <algorithm>
#include <stdexcept>
#include <utility>

namespace insanity {

namespace {

// Target initialization runs once per process.
void ensure_native_target() {
  static bool done = false;
  if (done) return;
  llvm::InitializeNativeTarget();
  llvm::InitializeNativeTargetAsmPrinter();
  llvm::InitializeNativeTargetAsmParser();
  llvm::InitializeNativeTargetDisassembler();
  done = true;
}

llvm::Type* opaque_ptr(llvm::LLVMContext& ctx) {
  return llvm::PointerType::getUnqual(ctx);
}

}  // namespace

LLVMBackend::LLVMBackend(bool freestanding) : freestanding_(freestanding) {
  ensure_native_target();
  context_ = std::make_unique<llvm::LLVMContext>();
  module_ = std::make_unique<llvm::Module>("insanity_program", *context_);
  builder_ = std::make_unique<llvm::IRBuilder<>>(*context_);

  // Set data layout + triple early so LLVM can validate inline asm
  // constraints during IR generation (mirrors codegen.rs::CodeGen::new).
  std::string triple_str = llvm::sys::getDefaultTargetTriple();
  llvm::Triple triple(triple_str);
  std::string err;
  const llvm::Target* target = llvm::TargetRegistry::lookupTarget(triple, err);
  if (target) {
    std::unique_ptr<llvm::TargetMachine> tm(target->createTargetMachine(
        triple, "generic", "", llvm::TargetOptions(), std::nullopt,
        std::nullopt));
    if (tm) {
      module_->setDataLayout(tm->createDataLayout());
      module_->setTargetTriple(triple);
    }
  }

  if (!freestanding_) {
    llvm::Type* i32 = builder_->getInt32Ty();
    llvm::Type* i64 = builder_->getInt64Ty();
    llvm::Type* ptr = opaque_ptr(*context_);

    auto* printf_ty = llvm::FunctionType::get(i32, {ptr}, true);
    print_fn_ = llvm::Function::Create(printf_ty,
                                       llvm::GlobalValue::ExternalLinkage,
                                       "printf", module_.get());

    auto* malloc_ty = llvm::FunctionType::get(ptr, {i64}, false);
    malloc_fn_ = llvm::Function::Create(malloc_ty,
                                        llvm::GlobalValue::ExternalLinkage,
                                        "malloc", module_.get());

    auto* free_ty = llvm::FunctionType::get(builder_->getVoidTy(), {ptr}, false);
    free_fn_ = llvm::Function::Create(free_ty,
                                      llvm::GlobalValue::ExternalLinkage,
                                      "free", module_.get());
  }
}

LLVMBackend::~LLVMBackend() = default;

bool LLVMBackend::is_int(const llvm::Value* v) {
  return v->getType()->isIntegerTy();
}

bool LLVMBackend::is_float(const llvm::Value* v) {
  return v->getType()->isFloatingPointTy();
}

bool LLVMBackend::is_ptr(const llvm::Value* v) {
  return v->getType()->isPointerTy();
}

// ---------------------------------------------------------------------------
// Program lowering
// ---------------------------------------------------------------------------

bool LLVMBackend::compile(const Program& prog, std::string& err) {
  try {
    func_returns_.clear();
    for (const auto& f : prog.funcs) func_returns_[f.name] = f.ret;

    // First pass: create opaque struct types.
    for (const auto& sd : prog.structs) {
      auto* st = llvm::StructType::create(*context_, sd.name);
      struct_map_[sd.name] = StructInfo{sd.fields, st};
    }

    // Second pass: set struct bodies (packed supported).
    for (const auto& sd : prog.structs) {
      std::vector<llvm::Type*> field_tys;
      field_tys.reserve(sd.fields.size());
      for (const auto& f : sd.fields) field_tys.push_back(llvm_type(f.ty));
      auto* st = static_cast<llvm::StructType*>(struct_map_[sd.name].llvm_type);
      st->setBody(field_tys, sd.packed);
    }

    // Globals (with zero-init when no initializer, and a static slot in the
    // root scope so references resolve).
    enter_scope();
    for (const auto& g : prog.globals) {
      llvm::Type* ty = llvm_type(g.ty);
      llvm::Constant* init = nullptr;
      if (g.init) {
        llvm::Constant* c = compile_global_init(*g.init);
        if (c && ty->isIntegerTy() && c->getType()->isIntegerTy()) {
          unsigned vw = c->getType()->getIntegerBitWidth();
          unsigned tw = ty->getIntegerBitWidth();
          if (vw > tw) {
            c = llvm::ConstantFoldCastInstruction(llvm::Instruction::Trunc, c, ty);
          } else if (vw < tw) {
            c = llvm::ConstantFoldCastInstruction(llvm::Instruction::ZExt, c, ty);
          }
        } else if (c && ty->isFloatingPointTy() && c->getType()->isFloatingPointTy()) {
          unsigned vw = c->getType()->getScalarSizeInBits();
          unsigned tw = ty->getScalarSizeInBits();
          if (vw != tw) {
            c = llvm::ConstantFoldCastInstruction(
                vw > tw ? llvm::Instruction::FPTrunc : llvm::Instruction::FPExt, c, ty);
          }
        } else if (c && ty->isFloatingPointTy() && c->getType()->isIntegerTy()) {
          c = llvm::ConstantFoldCastInstruction(llvm::Instruction::SIToFP, c, ty);
        } else if (c && ty->isIntegerTy() && c->getType()->isFloatingPointTy()) {
          c = llvm::ConstantFoldCastInstruction(llvm::Instruction::FPToSI, c, ty);
        } else if (c && c->getType() != ty) {
          c = nullptr;
        }
        if (c) init = c;
      }
      if (!init) init = llvm::Constant::getNullValue(ty);

      auto* gv = new llvm::GlobalVariable(*module_, ty, false,
                                          llvm::GlobalValue::ExternalLinkage,
                                          init, g.name);
      if (g.section) gv->setSection(*g.section);
      if (g.align) gv->setAlignment(llvm::Align(*g.align));
      if (g.used) gv->setLinkage(llvm::GlobalValue::InternalLinkage);
      variables_.back()[g.name] = VariableInfo{gv, g.ty, false};
    }

    // Functions: declare all, then compile bodies (forward calls resolve).
    for (const auto& f : prog.funcs) declare_function(f);
    for (const auto& f : prog.funcs) compile_function_body(f);

    std::string verify_err;
    llvm::raw_string_ostream os(verify_err);
    if (llvm::verifyModule(*module_, &os)) {
      os.flush();
      err = "LLVM verification failed: " + verify_err;
      return false;
    }
  } catch (const std::exception& e) {
    err = e.what();
    return false;
  }
  return true;
}

std::string LLVMBackend::emit_ir() const {
  std::string out;
  llvm::raw_string_ostream os(out);
  module_->print(os, nullptr);
  os.flush();
  return out;
}

bool LLVMBackend::emit_object(const std::string& path, std::string& err) const {
  llvm::Triple triple = module_->getTargetTriple();
  std::string t_err;
  const llvm::Target* target = llvm::TargetRegistry::lookupTarget(triple, t_err);
  if (!target) {
    err = "target lookup error: " + t_err;
    return false;
  }
  std::unique_ptr<llvm::TargetMachine> tm(target->createTargetMachine(
      triple, "generic", "", llvm::TargetOptions(), std::nullopt, std::nullopt));
  if (!tm) {
    err = "failed to create target machine";
    return false;
  }

  std::error_code ec;
  llvm::raw_fd_ostream out(path, ec, llvm::sys::fs::OF_None);
  if (ec) {
    err = ec.message();
    return false;
  }

  llvm::legacy::PassManager pm;
  if (tm->addPassesToEmitFile(pm, out, nullptr, llvm::CodeGenFileType::ObjectFile)) {
    err = "target does not support object emission";
    return false;
  }
  pm.run(*module_);
  out.flush();
  return true;
}

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

llvm::Type* LLVMBackend::llvm_type(const Type& ty) {
  switch (ty.kind) {
    case Type::Kind::Int:
    case Type::Kind::I32:
    case Type::Kind::U32:
    case Type::Kind::Bool:
      return builder_->getInt32Ty();
    case Type::Kind::I8:
    case Type::Kind::U8:
    case Type::Kind::Char:
      return builder_->getInt8Ty();
    case Type::Kind::I16:
    case Type::Kind::U16:
      return builder_->getInt16Ty();
    case Type::Kind::I64:
    case Type::Kind::U64:
    case Type::Kind::Usize:
      return builder_->getInt64Ty();
    case Type::Kind::Float:
    case Type::Kind::F32:
      return builder_->getFloatTy();
    case Type::Kind::F64:
      return builder_->getDoubleTy();
    case Type::Kind::Str:
    case Type::Kind::Mem:
      return opaque_ptr(*context_);
    case Type::Kind::Ptr:
    case Type::Kind::PtrVolatile:
      return opaque_ptr(*context_);
    case Type::Kind::Struct: {
      auto it = struct_map_.find(ty.name);
      if (it == struct_map_.end())
        throw std::runtime_error("unknown struct '" + ty.name + "'");
      return it->second.llvm_type;
    }
    case Type::Kind::Array: {
      llvm::Type* elem = llvm_type(*ty.pointee);
      return llvm::ArrayType::get(elem, ty.arrayLen);
    }
    case Type::Kind::Void:
      throw std::runtime_error("void is not a basic type");
  }
  throw std::runtime_error("unknown type");
}

llvm::Value* LLVMBackend::cast_int_to_type(llvm::Value* val, llvm::Type* target) {
  if (is_int(val) && target->isIntegerTy()) {
    unsigned src = val->getType()->getIntegerBitWidth();
    unsigned dst = target->getIntegerBitWidth();
    if (src < dst) return builder_->CreateSExt(val, target, "ext");
    if (src > dst) return builder_->CreateTrunc(val, target, "trunc");
  } else if (is_float(val) && target->isFloatingPointTy()) {
    unsigned src = val->getType()->getScalarSizeInBits();
    unsigned dst = target->getScalarSizeInBits();
    if (src > dst) return builder_->CreateFPTrunc(val, target, "ftrunc");
    if (src < dst) return builder_->CreateFPExt(val, target, "fext");
  } else if (is_int(val) && target->isFloatingPointTy()) {
    return builder_->CreateSIToFP(val, target, "inttofloat");
  } else if (is_float(val) && target->isIntegerTy()) {
    return builder_->CreateFPToSI(val, target, "floattoint");
  }
  return val;
}

llvm::Value* LLVMBackend::compile_cast(llvm::Value* val, llvm::Type* target_ty,
                                       const Type& /*target*/) {
  if (is_int(val) && target_ty->isPointerTy()) {
    return builder_->CreateIntToPtr(val, opaque_ptr(*context_), "inttoptr");
  }
  if (is_ptr(val) && target_ty->isIntegerTy()) {
    return builder_->CreatePtrToInt(val, target_ty, "ptrtoint");
  }
  if (is_int(val) && target_ty->isIntegerTy()) {
    return cast_int_to_type(val, target_ty);
  }
  if (is_int(val) && target_ty->isFloatingPointTy()) {
    return builder_->CreateSIToFP(val, target_ty, "inttofloat");
  }
  if (is_float(val) && target_ty->isIntegerTy()) {
    return builder_->CreateFPToSI(val, target_ty, "floattoint");
  }
  return val;
}

// ---------------------------------------------------------------------------
// Constants (global initializers)
// ---------------------------------------------------------------------------

llvm::Constant* LLVMBackend::compile_global_init(const Expr& expr) {
  switch (expr.kind) {
    case Expr::Kind::IntLit:
      return llvm::ConstantInt::get(builder_->getInt64Ty(),
                                    static_cast<uint64_t>(expr.intVal), false);
    case Expr::Kind::FloatLit:
      return llvm::ConstantFP::get(builder_->getDoubleTy(), expr.floatVal);
    case Expr::Kind::BoolLit:
      return llvm::ConstantInt::get(builder_->getInt1Ty(),
                                    expr.boolVal ? 1 : 0);
    case Expr::Kind::StrLit: {
      auto* data = llvm::ConstantDataArray::getString(*context_, expr.strVal);
      auto* gv = new llvm::GlobalVariable(*module_, data->getType(), true,
                                          llvm::GlobalValue::PrivateLinkage,
                                          data, "str");
      return gv;
    }
    case Expr::Kind::Not: {
      llvm::Constant* c = compile_global_init(*expr.a);
      if (!c || !c->getType()->isIntegerTy()) return nullptr;
      llvm::Constant* zero = llvm::Constant::getNullValue(c->getType());
      return llvm::ConstantFoldCompareInstruction(llvm::CmpInst::ICMP_EQ, c, zero);
    }
    case Expr::Kind::BNot: {
      llvm::Constant* c = compile_global_init(*expr.a);
      if (!c || !c->getType()->isIntegerTy()) return nullptr;
      llvm::Constant* ones = llvm::Constant::getAllOnesValue(c->getType());
      return llvm::ConstantFoldBinaryInstruction(llvm::Instruction::Xor, c, ones);
    }
    case Expr::Kind::BinOp: {
      llvm::Constant* l = compile_global_init(*expr.a);
      llvm::Constant* r = compile_global_init(*expr.b);
      if (!l || !r) return nullptr;
      if (!l->getType()->isIntegerTy() || !r->getType()->isIntegerTy()) return nullptr;
      llvm::Constant* zero = llvm::Constant::getNullValue(l->getType());
      switch (expr.op) {
        case BinOp::Add:
          return llvm::ConstantFoldBinaryInstruction(llvm::Instruction::Add, l, r);
        case BinOp::Sub:
          return llvm::ConstantFoldBinaryInstruction(llvm::Instruction::Sub, l, r);
        case BinOp::Mul:
          return llvm::ConstantFoldBinaryInstruction(llvm::Instruction::Mul, l, r);
        case BinOp::Div:
          if (r->isNullValue()) return nullptr;
          return llvm::ConstantFoldBinaryInstruction(llvm::Instruction::SDiv, l, r);
        case BinOp::Rem:
          if (r->isNullValue()) return nullptr;
          return llvm::ConstantFoldBinaryInstruction(llvm::Instruction::SRem, l, r);
        case BinOp::Shl:
          if (!llvm::cast<llvm::ConstantInt>(r)->getValue().ult(64)) return nullptr;
          return llvm::ConstantFoldBinaryInstruction(llvm::Instruction::Shl, l, r);
        case BinOp::Shr:
          if (!llvm::cast<llvm::ConstantInt>(r)->getValue().ult(64)) return nullptr;
          return llvm::ConstantFoldBinaryInstruction(llvm::Instruction::LShr, l, r);
        case BinOp::BitAnd:
          return llvm::ConstantFoldBinaryInstruction(llvm::Instruction::And, l, r);
        case BinOp::BitOr:
          return llvm::ConstantFoldBinaryInstruction(llvm::Instruction::Or, l, r);
        case BinOp::BitXor:
          return llvm::ConstantFoldBinaryInstruction(llvm::Instruction::Xor, l, r);
        case BinOp::Eq:
          return llvm::ConstantFoldCompareInstruction(llvm::CmpInst::ICMP_EQ, l, r);
        case BinOp::Neq:
          return llvm::ConstantFoldCompareInstruction(llvm::CmpInst::ICMP_NE, l, r);
        case BinOp::Lt:
          return llvm::ConstantFoldCompareInstruction(llvm::CmpInst::ICMP_SLT, l, r);
        case BinOp::Gt:
          return llvm::ConstantFoldCompareInstruction(llvm::CmpInst::ICMP_SGT, l, r);
        case BinOp::Le:
          return llvm::ConstantFoldCompareInstruction(llvm::CmpInst::ICMP_SLE, l, r);
        case BinOp::Ge:
          return llvm::ConstantFoldCompareInstruction(llvm::CmpInst::ICMP_SGE, l, r);
        case BinOp::And: {
          llvm::Constant* lb =
              llvm::ConstantFoldCompareInstruction(llvm::CmpInst::ICMP_NE, l, zero);
          llvm::Constant* rb =
              llvm::ConstantFoldCompareInstruction(llvm::CmpInst::ICMP_NE, r, zero);
          return llvm::ConstantFoldBinaryInstruction(llvm::Instruction::And, lb, rb);
        }
        case BinOp::Or: {
          llvm::Constant* lb =
              llvm::ConstantFoldCompareInstruction(llvm::CmpInst::ICMP_NE, l, zero);
          llvm::Constant* rb =
              llvm::ConstantFoldCompareInstruction(llvm::CmpInst::ICMP_NE, r, zero);
          return llvm::ConstantFoldBinaryInstruction(llvm::Instruction::Or, lb, rb);
        }
      }
      return nullptr;
    }
    case Expr::Kind::Cast: {
      llvm::Constant* c = compile_global_init(*expr.a);
      if (!c) return nullptr;
      llvm::Type* target_ty = llvm_type(expr.castTy);
      if (c->getType() == target_ty) return c;
      llvm::Constant* folded = nullptr;
      if (c->getType()->isIntegerTy() && target_ty->isIntegerTy()) {
        unsigned src = c->getType()->getIntegerBitWidth();
        unsigned dst = target_ty->getIntegerBitWidth();
        if (src < dst)
          folded = llvm::ConstantFoldCastInstruction(llvm::Instruction::SExt,
                                                     c, target_ty);
        else if (src > dst)
          folded = llvm::ConstantFoldCastInstruction(llvm::Instruction::Trunc,
                                                     c, target_ty);
      } else if (c->getType()->isIntegerTy() && target_ty->isFloatingPointTy()) {
        folded = llvm::ConstantFoldCastInstruction(llvm::Instruction::SIToFP,
                                                   c, target_ty);
      } else if (c->getType()->isFloatingPointTy() && target_ty->isIntegerTy()) {
        folded = llvm::ConstantFoldCastInstruction(llvm::Instruction::FPToSI,
                                                   c, target_ty);
      } else if (c->getType()->isFloatingPointTy() && target_ty->isFloatingPointTy()) {
        if (c->getType()->getScalarSizeInBits() > target_ty->getScalarSizeInBits())
          folded = llvm::ConstantFoldCastInstruction(llvm::Instruction::FPTrunc,
                                                     c, target_ty);
        else if (c->getType()->getScalarSizeInBits() < target_ty->getScalarSizeInBits())
          folded = llvm::ConstantFoldCastInstruction(llvm::Instruction::FPExt,
                                                     c, target_ty);
      } else if (c->getType()->isPointerTy() && target_ty->isIntegerTy()) {
        folded = llvm::ConstantFoldCastInstruction(llvm::Instruction::PtrToInt,
                                                   c, target_ty);
      } else if (c->getType()->isIntegerTy() && target_ty->isPointerTy()) {
        folded = llvm::ConstantFoldCastInstruction(llvm::Instruction::IntToPtr,
                                                   c, target_ty);
      }
      return folded;
    }
    default:
      return nullptr;
  }
}

// ---------------------------------------------------------------------------
// Functions
// ---------------------------------------------------------------------------

void LLVMBackend::declare_function(const Function& f) {
  std::vector<llvm::Type*> param_tys;
  param_tys.reserve(f.params.size());
  for (const auto& p : f.params) param_tys.push_back(llvm_type(p.ty));
  llvm::FunctionType* fn_ty;
  if (f.ret.kind == Type::Kind::Void) {
    fn_ty = llvm::FunctionType::get(builder_->getVoidTy(), param_tys, false);
  } else {
    fn_ty = llvm::FunctionType::get(llvm_type(f.ret), param_tys, false);
  }
  llvm::Function::Create(fn_ty, llvm::GlobalValue::ExternalLinkage, f.name,
                         module_.get());
}

void LLVMBackend::compile_function_body(const Function& f) {
  llvm::Function* function = module_->getFunction(f.name);
  if (!function) return;

  auto* entry = llvm::BasicBlock::Create(*context_, "entry", function);
  builder_->SetInsertPoint(entry);

  current_function_ = function;
  terminated_ = false;
  enter_scope();

  unsigned i = 0;
  for (const auto& param : f.params) {
    llvm::Value* llvm_param = function->getArg(i);
    ++i;
    llvm::Value* alloca = build_alloca(param.ty, param.name);
    builder_->CreateStore(llvm_param, alloca);
    declare_variable(param.name, VariableInfo{alloca, param.ty, false});
  }

  for (const auto& stmt : f.body) {
    if (terminated_) break;
    compile_stmt(stmt);
  }

  finish_function_body(f.ret);
  exit_scope();
  current_function_ = nullptr;
}

void LLVMBackend::finish_function_body(const Type& return_ty) {
  if (terminated_) return;
  if (return_ty.kind == Type::Kind::Void) {
    builder_->CreateRetVoid();
    return;
  }
  llvm::Type* t = llvm_type(return_ty);
  if (t->isIntegerTy()) {
    builder_->CreateRet(llvm::ConstantInt::get(t, 0));
  } else if (t->isFloatingPointTy()) {
    builder_->CreateRet(llvm::ConstantFP::get(t, 0.0));
  } else if (t->isPointerTy()) {
    builder_->CreateRet(llvm::Constant::getNullValue(t));
  }
}

// ---------------------------------------------------------------------------
// Scopes
// ---------------------------------------------------------------------------

void LLVMBackend::enter_scope() {
  variables_.emplace_back();
}

void LLVMBackend::exit_scope() {
  variables_.pop_back();
}

LLVMBackend::VariableInfo* LLVMBackend::lookup_variable(const std::string& name) {
  for (auto it = variables_.rbegin(); it != variables_.rend(); ++it) {
    auto found = it->find(name);
    if (found != it->end()) return &found->second;
  }
  return nullptr;
}

void LLVMBackend::declare_variable(const std::string& name, VariableInfo info) {
  if (!variables_.empty()) variables_.back()[name] = std::move(info);
}

// ---------------------------------------------------------------------------
// Statements
// ---------------------------------------------------------------------------

void LLVMBackend::compile_stmt(const Stmt& stmt) {
  switch (stmt.kind) {
    case Stmt::Kind::Var:
      compile_var_decl(stmt.varName, stmt.varTy, stmt.dynamic, stmt.init.get());
      break;
    case Stmt::Kind::Print:
      if (!freestanding_) compile_print(stmt.args);
      break;
    case Stmt::Kind::If:
      compile_if(*stmt.cond, stmt.thenBlock, stmt.elseStmt.get());
      break;
    case Stmt::Kind::Block:
      enter_scope();
      for (const auto& s : stmt.block) {
        if (terminated_) break;
        compile_stmt(s);
      }
      exit_scope();
      break;
    case Stmt::Kind::Return:
      compile_return(stmt.retVal.get());
      break;
    case Stmt::Kind::Assign:
      compile_assign(*stmt.target, *stmt.value);
      break;
    case Stmt::Kind::Asm:
      compile_asm(stmt.asmCode, stmt.asmVolatile, stmt.asmOutputs, stmt.asmInputs);
      break;
    case Stmt::Kind::While:
      compile_while(*stmt.cond, stmt.block);
      break;
    case Stmt::Kind::Loop:
      compile_loop(stmt.block);
      break;
    case Stmt::Kind::Break:
      compile_break();
      break;
    case Stmt::Kind::MemAlloc:
      if (!freestanding_) compile_mem_alloc(stmt.allocTarget, *stmt.allocSize, stmt.unit);
      break;
    case Stmt::Kind::MemFree:
      if (!freestanding_) compile_mem_free(stmt.freeTargets);
      break;
    case Stmt::Kind::ExprStmt:
      (void)compile_expr(*stmt.expr);
      break;
  }
}

void LLVMBackend::compile_return(const Expr* value) {
  llvm::Function* function = current_function_;
  if (!function) return;
  bool is_void = function->getReturnType()->isVoidTy();
  if (value && !is_void) {
    llvm::Value* val = compile_expr(*value);
    llvm::Type* ret_llvm = function->getReturnType();
    val = cast_int_to_type(val, ret_llvm);
    builder_->CreateRet(val);
    terminated_ = true;
  } else {
    builder_->CreateRetVoid();
    terminated_ = true;
  }
}

void LLVMBackend::compile_asm(const std::string& code, bool volatile_,
                              const std::vector<Operand>& outputs,
                              const std::vector<Operand>& inputs) {
  std::string asm_code = translate_asm_string(code);
  if (outputs.empty() && inputs.empty()) {
    auto* fn_ty = llvm::FunctionType::get(builder_->getVoidTy(), {}, false);
    auto* asm_ = llvm::InlineAsm::get(fn_ty, asm_code, "", volatile_, false);
    builder_->CreateCall(asm_, {});
    return;
  }

  std::vector<llvm::Value*> input_vals;
  input_vals.reserve(inputs.size());
  for (const auto& op : inputs) input_vals.push_back(compile_expr(*op.expr));

  std::vector<llvm::Type*> input_types;
  input_types.reserve(input_vals.size());
  for (llvm::Value* v : input_vals) input_types.push_back(v->getType());

  std::vector<std::string> parts;
  parts.reserve(outputs.size() + inputs.size());
  for (const auto& o : outputs) parts.push_back(o.constraint);
  for (const auto& i : inputs) parts.push_back(i.constraint);
  std::string constraints;
  for (size_t k = 0; k < parts.size(); ++k) {
    if (k) constraints.push_back(',');
    constraints += parts[k];
  }

  if (outputs.empty()) {
    auto* fn_ty = llvm::FunctionType::get(builder_->getVoidTy(), input_types, false);
    auto* asm_ = llvm::InlineAsm::get(fn_ty, asm_code, constraints, volatile_, false);
    builder_->CreateCall(asm_, input_vals);
  } else if (outputs.size() == 1) {
    const Operand& out_op = outputs[0];
    llvm::Value* ptr = compile_target_ptr(*out_op.expr);
    Type target_ty;
    if (ptr && resolve_target_type(*out_op.expr, target_ty)) {
      llvm::Type* llvm_out_ty = llvm_type(target_ty);
      auto* fn_ty = llvm::FunctionType::get(llvm_out_ty, input_types, false);
      auto* asm_ = llvm::InlineAsm::get(fn_ty, asm_code, constraints, volatile_, false);
      llvm::Value* call_val = builder_->CreateCall(asm_, input_vals, "asm_result");
      llvm::Value* result = cast_int_to_type(call_val, llvm_out_ty);
      builder_->CreateStore(result, ptr);
    }
  }
}

void LLVMBackend::compile_while(const Expr& condition, const std::vector<Stmt>& body) {
  llvm::Function* function = current_function_;
  if (!function) return;

  auto* cond_bb = llvm::BasicBlock::Create(*context_, "while_cond", function);
  auto* body_bb = llvm::BasicBlock::Create(*context_, "while_body", function);
  auto* exit_bb = llvm::BasicBlock::Create(*context_, "while_exit", function);

  builder_->CreateBr(cond_bb);

  builder_->SetInsertPoint(cond_bb);
  llvm::Value* cond_val = compile_expr(condition);
  if (is_int(cond_val)) {
    llvm::Value* cond_i1 = builder_->CreateICmpNE(
        cond_val, llvm::ConstantInt::get(builder_->getInt32Ty(), 0), "whilecond");
    builder_->CreateCondBr(cond_i1, body_bb, exit_bb);
  } else if (is_ptr(cond_val)) {
    llvm::Value* cond_i1 = builder_->CreateIsNotNull(cond_val, "whilecond");
    builder_->CreateCondBr(cond_i1, body_bb, exit_bb);
  } else {
    builder_->CreateBr(body_bb);
  }

  builder_->SetInsertPoint(body_bb);
  enter_scope();
  loop_exits_.push_back(exit_bb);
  for (const auto& s : body) {
    if (terminated_) break;
    compile_stmt(s);
  }
  loop_exits_.pop_back();
  exit_scope();
  if (!terminated_) builder_->CreateBr(cond_bb);
  terminated_ = false;

  builder_->SetInsertPoint(exit_bb);
}

void LLVMBackend::compile_loop(const std::vector<Stmt>& body) {
  llvm::Function* function = current_function_;
  if (!function) return;

  auto* loop_bb = llvm::BasicBlock::Create(*context_, "loop_body", function);
  auto* exit_bb = llvm::BasicBlock::Create(*context_, "loop_exit", function);

  builder_->CreateBr(loop_bb);

  builder_->SetInsertPoint(loop_bb);
  enter_scope();
  loop_exits_.push_back(exit_bb);
  for (const auto& s : body) {
    if (terminated_) break;
    compile_stmt(s);
  }
  loop_exits_.pop_back();
  exit_scope();
  if (!terminated_) builder_->CreateBr(loop_bb);
  terminated_ = false;

  builder_->SetInsertPoint(exit_bb);
}

void LLVMBackend::compile_break() {
  if (!loop_exits_.empty()) {
    builder_->CreateBr(loop_exits_.back());
    terminated_ = true;
  }
}

void LLVMBackend::compile_var_decl(const std::string& name, const Type& ty,
                                   bool dynamic, const Expr* init) {
  llvm::Value* ptr = build_alloca(ty, name);
  declare_variable(name, VariableInfo{ptr, ty, dynamic});

  if (init) {
    llvm::Value* store_val = compile_expr(*init);
    llvm::Type* decl_llvm = llvm_type(ty);
    store_val = cast_int_to_type(store_val, decl_llvm);
    builder_->CreateStore(store_val, ptr);
  } else if (ty.kind == Type::Kind::Mem && dynamic) {
    builder_->CreateStore(llvm::Constant::getNullValue(opaque_ptr(*context_)), ptr);
  }
}

llvm::Value* LLVMBackend::build_alloca(const Type& ty, const std::string& name) {
  if (ty.kind == Type::Kind::Struct) {
    return builder_->CreateAlloca(llvm_type(ty), nullptr, ty.name);
  }
  return builder_->CreateAlloca(llvm_type(ty), nullptr, name);
}

void LLVMBackend::compile_print(const std::vector<std::shared_ptr<Expr>>& args) {
  if (!print_fn_) return;
  for (const auto& arg : args) {
    llvm::Value* val = compile_expr(*arg);
    if (is_int(val)) {
      llvm::Constant* fmt = builder_->CreateGlobalString("%d", "fmt_int");
      builder_->CreateCall(print_fn_, {fmt, val}, "print_call");
    } else if (is_float(val)) {
      llvm::Constant* fmt = builder_->CreateGlobalString("%f", "fmt_float");
      if (val->getType()->getScalarSizeInBits() == 32) {
        val = builder_->CreateFPExt(val, builder_->getDoubleTy(), "print_fpext");
      }
      builder_->CreateCall(print_fn_, {fmt, val}, "print_call");
    } else if (is_ptr(val)) {
      llvm::Constant* fmt = builder_->CreateGlobalString("%s", "fmt_str");
      builder_->CreateCall(print_fn_, {fmt, val}, "print_call");
    }
  }
}

void LLVMBackend::compile_if(const Expr& condition, const std::vector<Stmt>& then_block,
                             const Stmt* else_stmt) {
  llvm::Function* function = current_function_;
  if (!function) return;

  llvm::Value* cond_val = compile_expr(condition);
  llvm::Value* cond_i1;
  if (is_int(cond_val)) {
    cond_i1 = builder_->CreateICmpNE(
        cond_val, llvm::ConstantInt::get(builder_->getInt32Ty(), 0), "ifcond");
  } else {
    return;
  }

  auto* then_bb = llvm::BasicBlock::Create(*context_, "if_then", function);
  auto* else_bb = llvm::BasicBlock::Create(*context_, "if_else", function);
  auto* merge_bb = llvm::BasicBlock::Create(*context_, "if_merge", function);

  builder_->CreateCondBr(cond_i1, then_bb, else_bb);

  builder_->SetInsertPoint(then_bb);
  enter_scope();
  for (const auto& s : then_block) {
    if (terminated_) break;
    compile_stmt(s);
  }
  exit_scope();
  if (!terminated_) builder_->CreateBr(merge_bb);
  bool then_terminated = terminated_;
  terminated_ = false;

  builder_->SetInsertPoint(else_bb);
  terminated_ = false;
  if (else_stmt) {
    if (else_stmt->kind == Stmt::Kind::If) {
      compile_if(*else_stmt->cond, else_stmt->thenBlock, else_stmt->elseStmt.get());
    } else if (else_stmt->kind == Stmt::Kind::Block) {
      enter_scope();
      for (const auto& s : else_stmt->block) {
        if (terminated_) break;
        compile_stmt(s);
      }
      exit_scope();
      if (!terminated_) builder_->CreateBr(merge_bb);
    } else {
      enter_scope();
      compile_stmt(*else_stmt);
      exit_scope();
      if (!terminated_) builder_->CreateBr(merge_bb);
    }
  } else {
    builder_->CreateBr(merge_bb);
  }

  bool else_terminated = terminated_;
  terminated_ = then_terminated && else_terminated;

  if (!terminated_) builder_->SetInsertPoint(merge_bb);
}

void LLVMBackend::compile_mem_alloc(const std::string& target, const Expr& size,
                                    char unit) {
  if (!malloc_fn_) return;
  VariableInfo* info = lookup_variable(target);
  if (!info) return;

  llvm::Value* size_val = compile_expr(size);
  if (!is_int(size_val)) return;

  uint64_t multiplier = 1;
  switch (unit) {
    case 'K': multiplier = 1024; break;
    case 'M': multiplier = 1024 * 1024; break;
    case 'G': multiplier = 1024 * 1024 * 1024; break;
    default: break;
  }
  llvm::Value* mult = llvm::ConstantInt::get(builder_->getInt64Ty(), multiplier);
  llvm::Value* ext = builder_->CreateZExt(size_val, builder_->getInt64Ty(), "size_ext");
  llvm::Value* alloc_size = builder_->CreateMul(ext, mult, "alloc_size");

  llvm::Value* result = builder_->CreateCall(malloc_fn_, {alloc_size}, "malloc_result");
  builder_->CreateStore(result, info->ptr);
}

void LLVMBackend::compile_mem_free(const std::vector<std::string>& targets) {
  if (!free_fn_) return;
  llvm::Type* ptr = opaque_ptr(*context_);

  for (const auto& target : targets) {
    if (target == "all") {
      std::vector<VariableInfo> to_free;
      for (auto& scope : variables_) {
        for (auto& kv : scope) {
          if (kv.second.dynamic && kv.second.ty.kind == Type::Kind::Mem) {
            to_free.push_back(kv.second);
          }
        }
      }
      for (auto& info : to_free) {
        llvm::Value* loaded = builder_->CreateLoad(ptr, info.ptr, "loaded_ptr");
        builder_->CreateCall(free_fn_, {loaded});
        builder_->CreateStore(llvm::Constant::getNullValue(ptr), info.ptr);
      }
      continue;
    }

    VariableInfo* info = lookup_variable(target);
    if (!info) continue;
    llvm::Value* loaded = builder_->CreateLoad(ptr, info->ptr, "loaded_ptr");
    builder_->CreateCall(free_fn_, {loaded});
    builder_->CreateStore(llvm::Constant::getNullValue(ptr), info->ptr);
  }
}

void LLVMBackend::compile_assign(const Expr& target, const Expr& value) {
  llvm::Value* val = compile_expr(value);
  llvm::Value* ptr = compile_target_ptr(target);
  if (!ptr) return;
  Type target_ty;
  if (resolve_target_type(target, target_ty)) {
    llvm::Type* llvm_ty = llvm_type(target_ty);
    val = cast_int_to_type(val, llvm_ty);
    builder_->CreateStore(val, ptr);
  }
}

// ---------------------------------------------------------------------------
// Lvalue resolution
// ---------------------------------------------------------------------------

llvm::Value* LLVMBackend::compile_target_ptr(const Expr& target) {
  switch (target.kind) {
    case Expr::Kind::Ident: {
      VariableInfo* info = lookup_variable(target.identVal);
      return info ? info->ptr : nullptr;
    }
    case Expr::Kind::Field:
      return compile_field_ptr(*target.a, target.strVal);
    case Expr::Kind::Deref: {
      llvm::Value* ptr_val = compile_expr(*target.a);
      return is_ptr(ptr_val) ? ptr_val : nullptr;
    }
    case Expr::Kind::Index: {
      llvm::Value* base_ptr = compile_target_ptr(*target.a);
      if (!base_ptr) {
        llvm::Value* v = compile_expr(*target.a);
        if (is_ptr(v)) base_ptr = v;
      }
      if (!base_ptr) return nullptr;
      llvm::Value* idx = compile_expr(*target.b);
      if (!is_int(idx)) return nullptr;
      Type base_ty = resolve_expr_type(*target.a);
      llvm::Value* i64_zero = llvm::ConstantInt::get(builder_->getInt64Ty(), 0);
      switch (base_ty.kind) {
        case Type::Kind::Array: {
          llvm::Type* arr_ty = llvm_type(base_ty);
          llvm::Value* indices[] = {i64_zero, idx};
          return builder_->CreateGEP(arr_ty, base_ptr, indices, "array_idx");
        }
        case Type::Kind::Ptr:
        case Type::Kind::PtrVolatile: {
          llvm::Type* elem_ty = llvm_type(*base_ty.pointee);
          llvm::Value* indices[] = {idx};
          return builder_->CreateGEP(elem_ty, base_ptr, indices, "ptr_idx");
        }
        default:
          return nullptr;
      }
    }
    default:
      return nullptr;
  }
}

bool LLVMBackend::resolve_target_type(const Expr& target, Type& out) {
  switch (target.kind) {
    case Expr::Kind::Ident: {
      VariableInfo* info = lookup_variable(target.identVal);
      if (!info) return false;
      out = info->ty;
      return true;
    }
    case Expr::Kind::Field:
      return resolve_field_type(*target.a, target.strVal, out);
    case Expr::Kind::Deref: {
      Type inner_ty = resolve_expr_type(*target.a);
      if (inner_ty.kind == Type::Kind::Ptr || inner_ty.kind == Type::Kind::PtrVolatile) {
        out = *inner_ty.pointee;
        return true;
      }
      return false;
    }
    case Expr::Kind::Index: {
      Type base = resolve_expr_type(*target.a);
      if (base.kind == Type::Kind::Array || base.kind == Type::Kind::Ptr ||
          base.kind == Type::Kind::PtrVolatile) {
        out = *base.pointee;
        return true;
      }
      return false;
    }
    default:
      return false;
  }
}

Type LLVMBackend::resolve_expr_type(const Expr& expr) {
  switch (expr.kind) {
    case Expr::Kind::IntLit:
      return Type{Type::Kind::Int};
    case Expr::Kind::FloatLit:
      return Type{Type::Kind::Float};
    case Expr::Kind::StrLit:
      return Type{Type::Kind::Str};
    case Expr::Kind::BoolLit:
      return Type{Type::Kind::Bool};
    case Expr::Kind::Ident: {
      VariableInfo* info = lookup_variable(expr.identVal);
      if (info) return info->ty;
      return Type{Type::Kind::Void};
    }
    case Expr::Kind::Addr: {
      Type inner = resolve_expr_type(*expr.a);
      Type t;
      t.kind = Type::Kind::Ptr;
      t.pointee = std::make_shared<Type>(inner);
      return t;
    }
    case Expr::Kind::Deref: {
      Type inner = resolve_expr_type(*expr.a);
      if (inner.kind == Type::Kind::Ptr || inner.kind == Type::Kind::PtrVolatile) {
        return *inner.pointee;
      }
      return Type{Type::Kind::Void};
    }
    case Expr::Kind::Field: {
      Type f;
      if (resolve_field_type(*expr.a, expr.strVal, f)) return f;
      return Type{Type::Kind::Void};
    }
    case Expr::Kind::Cast:
      return expr.castTy;
    case Expr::Kind::Call: {
      auto it = func_returns_.find(expr.strVal);
      if (it != func_returns_.end()) return it->second;
      return Type{Type::Kind::Void};
    }
    case Expr::Kind::BinOp:
      return resolve_expr_type(*expr.a);
    case Expr::Kind::Not:
      return resolve_expr_type(*expr.a);
    case Expr::Kind::BNot:
      return resolve_expr_type(*expr.a);
    case Expr::Kind::Index: {
      Type base = resolve_expr_type(*expr.a);
      if (base.kind == Type::Kind::Array || base.kind == Type::Kind::Ptr ||
          base.kind == Type::Kind::PtrVolatile) {
        return *base.pointee;
      }
      return Type{Type::Kind::Void};
    }
    case Expr::Kind::SizeOf:
      return Type{Type::Kind::Usize};
  }
  return Type{Type::Kind::Void};
}

bool LLVMBackend::resolve_field_type(const Expr& expr, const std::string& field,
                                     Type& out) {
  Type base_ty = resolve_expr_type(expr);
  const Type* struct_ty = &base_ty;
  if (base_ty.kind == Type::Kind::Ptr || base_ty.kind == Type::Kind::PtrVolatile) {
    struct_ty = base_ty.pointee.get();
  }
  if (struct_ty->kind != Type::Kind::Struct) return false;
  auto it = struct_map_.find(struct_ty->name);
  if (it == struct_map_.end()) return false;
  for (const auto& f : it->second.fields) {
    if (f.name == field) {
      out = f.ty;
      return true;
    }
  }
  return false;
}

llvm::Value* LLVMBackend::compile_field_ptr(const Expr& base, const std::string& field) {
  switch (base.kind) {
    case Expr::Kind::Ident: {
      VariableInfo* info = lookup_variable(base.identVal);
      if (!info) return nullptr;
      llvm::Value* base_ptr;
      Type base_ty;
      if (info->ty.kind == Type::Kind::Ptr || info->ty.kind == Type::Kind::PtrVolatile) {
        base_ptr = builder_->CreateLoad(opaque_ptr(*context_), info->ptr, base.identVal);
        base_ty = *info->ty.pointee;
      } else {
        base_ptr = info->ptr;
        base_ty = info->ty;
      }
      return gep_field(base_ptr, base_ty, field);
    }
    case Expr::Kind::Field: {
      llvm::Value* inner_ptr = compile_field_ptr(*base.a, base.strVal);
      if (!inner_ptr) return nullptr;
      Type inner_ty;
      if (!resolve_field_type(*base.a, base.strVal, inner_ty)) return nullptr;
      return gep_field(inner_ptr, inner_ty, field);
    }
    case Expr::Kind::Deref: {
      llvm::Value* ptr_val = compile_expr(*base.a);
      if (!is_ptr(ptr_val)) return nullptr;
      Type inner_ty = resolve_expr_type(*base.a);
      if (inner_ty.kind != Type::Kind::Ptr && inner_ty.kind != Type::Kind::PtrVolatile) {
        return nullptr;
      }
      return gep_field(ptr_val, *inner_ty.pointee, field);
    }
    case Expr::Kind::Index: {
      llvm::Value* ptr = compile_target_ptr(base);
      if (!ptr) return nullptr;
      Type base_ty = resolve_expr_type(base);
      return gep_field(ptr, base_ty, field);
    }
    default:
      return nullptr;
  }
}

llvm::Value* LLVMBackend::gep_field(llvm::Value* base_ptr, const Type& base_ty,
                                    const std::string& field) {
  if (base_ty.kind != Type::Kind::Struct) return nullptr;
  auto it = struct_map_.find(base_ty.name);
  if (it == struct_map_.end()) return nullptr;
  unsigned idx = 0;
  bool found = false;
  for (const auto& f : it->second.fields) {
    if (f.name == field) {
      found = true;
      break;
    }
    ++idx;
  }
  if (!found) return nullptr;
  return builder_->CreateStructGEP(it->second.llvm_type, base_ptr, idx, field);
}

// ---------------------------------------------------------------------------
// Expressions
// ---------------------------------------------------------------------------

llvm::Value* LLVMBackend::compile_expr(const Expr& expr) {
  llvm::Type* i32 = builder_->getInt32Ty();
  llvm::Value* i32_zero = llvm::ConstantInt::get(i32, 0);

  switch (expr.kind) {
    case Expr::Kind::IntLit:
      return llvm::ConstantInt::get(builder_->getInt64Ty(),
                                    static_cast<uint64_t>(expr.intVal), false);
    case Expr::Kind::FloatLit:
      return llvm::ConstantFP::get(builder_->getDoubleTy(), expr.floatVal);
    case Expr::Kind::StrLit:
      return builder_->CreateGlobalString(expr.strVal, "str");
    case Expr::Kind::BoolLit:
      return llvm::ConstantInt::get(builder_->getInt1Ty(), expr.boolVal ? 1 : 0);
    case Expr::Kind::Ident: {
      VariableInfo* info = lookup_variable(expr.identVal);
      if (info) {
        if (info->ty.kind == Type::Kind::Array) return info->ptr;
        return builder_->CreateLoad(llvm_type(info->ty), info->ptr, expr.identVal);
      }
      return i32_zero;
    }
    case Expr::Kind::Addr: {
      if (expr.a->kind == Expr::Kind::Ident) {
        VariableInfo* info = lookup_variable(expr.a->identVal);
        if (info) return info->ptr;
        return llvm::Constant::getNullValue(opaque_ptr(*context_));
      }
      llvm::Value* p = compile_target_ptr(*expr.a);
      if (p) return p;
      return llvm::Constant::getNullValue(opaque_ptr(*context_));
    }
    case Expr::Kind::Deref: {
      llvm::Value* ptr_val = compile_expr(*expr.a);
      if (!is_ptr(ptr_val)) return i32_zero;
      Type inner_ty = resolve_expr_type(*expr.a);
      Type pointee_ty = Type{Type::Kind::U8};
      if (inner_ty.kind == Type::Kind::Ptr || inner_ty.kind == Type::Kind::PtrVolatile) {
        pointee_ty = *inner_ty.pointee;
      }
      return builder_->CreateLoad(llvm_type(pointee_ty), ptr_val, "deref");
    }
    case Expr::Kind::Field: {
      llvm::Value* ptr = compile_field_ptr(*expr.a, expr.strVal);
      if (ptr) {
        Type field_ty;
        if (resolve_field_type(*expr.a, expr.strVal, field_ty)) {
          return builder_->CreateLoad(llvm_type(field_ty), ptr, expr.strVal);
        }
      }
      return i32_zero;
    }
    case Expr::Kind::Cast: {
      llvm::Value* val = compile_expr(*expr.a);
      return compile_cast(val, llvm_type(expr.castTy), expr.castTy);
    }
    case Expr::Kind::BinOp:
      return compile_binary_op(*expr.a, expr.op, *expr.b);
    case Expr::Kind::Not: {
      llvm::Value* val = compile_expr(*expr.a);
      if (is_int(val)) {
        llvm::Value* zero = llvm::ConstantInt::get(val->getType(), 0);
        llvm::Value* cmp = builder_->CreateICmpEQ(val, zero, "not");
        return builder_->CreateZExt(cmp, i32, "not_ext");
      }
      return i32_zero;
    }
    case Expr::Kind::BNot: {
      llvm::Value* val = compile_expr(*expr.a);
      if (is_int(val)) {
        llvm::Value* all_ones = llvm::ConstantInt::getAllOnesValue(val->getType());
        return builder_->CreateXor(val, all_ones, "bnot");
      }
      return i32_zero;
    }
    case Expr::Kind::Index: {
      llvm::Value* base = nullptr;
      llvm::Value* cv = compile_expr(*expr.a);
      if (is_ptr(cv)) {
        base = cv;
      } else {
        base = compile_target_ptr(*expr.a);
        if (!base) return i32_zero;
      }
      llvm::Value* idx = compile_expr(*expr.b);
      if (!is_int(idx)) return i32_zero;
      Type base_ty = resolve_expr_type(*expr.a);
      llvm::Value* i64_zero = llvm::ConstantInt::get(builder_->getInt64Ty(), 0);
      switch (base_ty.kind) {
        case Type::Kind::Array: {
          llvm::Type* arr_ty = llvm_type(base_ty);
          llvm::Value* indices[] = {i64_zero, idx};
          llvm::Value* gep = builder_->CreateGEP(arr_ty, base, indices, "arr_idx");
          Type elem_ty = *base_ty.pointee;
          return builder_->CreateLoad(llvm_type(elem_ty), gep, "arr_load");
        }
        case Type::Kind::Ptr:
        case Type::Kind::PtrVolatile: {
          llvm::Type* elem_ty = llvm_type(*base_ty.pointee);
          llvm::Value* indices[] = {idx};
          llvm::Value* gep = builder_->CreateGEP(elem_ty, base, indices, "ptr_idx");
          return builder_->CreateLoad(elem_ty, gep, "ptr_load");
        }
        default:
          return i32_zero;
      }
    }
    case Expr::Kind::SizeOf: {
      llvm::Type* t = llvm_type(expr.castTy);
      llvm::TypeSize size = module_->getDataLayout().getTypeAllocSize(t);
      return llvm::ConstantInt::get(builder_->getInt64Ty(), size.getFixedValue());
    }
    case Expr::Kind::Call: {
      llvm::Function* f = module_->getFunction(expr.strVal);
      if (!f) return i32_zero;
      auto* ft = f->getFunctionType();
      std::vector<llvm::Value*> args;
      args.reserve(expr.args.size());
      for (size_t i = 0; i < expr.args.size(); ++i) {
        llvm::Value* v = compile_expr(*expr.args[i]);
        llvm::Type* pt = ft->getParamType(i);
        if (pt->isIntegerTy() && v->getType()->isIntegerTy()) {
          unsigned vw = v->getType()->getIntegerBitWidth();
          unsigned tw = pt->getIntegerBitWidth();
          if (vw < tw) {
            v = builder_->CreateZExt(v, pt, "arg_ext");
          } else if (vw > tw) {
            v = builder_->CreateTrunc(v, pt, "arg_trunc");
          }
        }
        args.push_back(v);
      }
      llvm::CallInst* call = nullptr;
      if (f->getReturnType()->isVoidTy()) {
        call = builder_->CreateCall(f, args);
      } else {
        call = builder_->CreateCall(f, args, "calltmp");
      }
      if (f->getReturnType()->isVoidTy()) return i32_zero;
      return call;
    }
  }
  return i32_zero;
}

llvm::Value* LLVMBackend::compile_binary_op(const Expr& lhs, BinOp op,
                                            const Expr& rhs) {
  llvm::Type* i32 = builder_->getInt32Ty();
  llvm::Value* lhs_val = compile_expr(lhs);
  llvm::Value* rhs_val = compile_expr(rhs);

  // Unify integer operand widths.
  if (is_int(lhs_val) && is_int(rhs_val)) {
    unsigned lw = lhs_val->getType()->getIntegerBitWidth();
    unsigned rw = rhs_val->getType()->getIntegerBitWidth();
    if (lw < rw) {
      lhs_val = builder_->CreateZExt(lhs_val, rhs_val->getType(), "l_ext");
    } else if (rw < lw) {
      rhs_val = builder_->CreateZExt(rhs_val, lhs_val->getType(), "r_ext");
    }
  }

  switch (op) {
    case BinOp::Add: {
      if (is_ptr(lhs_val) && is_int(rhs_val)) {
        Type pointee_ty = resolve_expr_type(lhs);
        if (pointee_ty.kind == Type::Kind::Ptr || pointee_ty.kind == Type::Kind::PtrVolatile) {
          llvm::Type* llvm_pointee = llvm_type(*pointee_ty.pointee);
          llvm::Value* indices[] = {rhs_val};
          return builder_->CreateGEP(llvm_pointee, lhs_val, indices, "ptr_add");
        }
        return lhs_val;
      }
      if (is_int(lhs_val) && is_int(rhs_val)) {
        return builder_->CreateAdd(lhs_val, rhs_val, "addtmp");
      }
      return lhs_val;
    }
    case BinOp::Sub: {
      if (is_ptr(lhs_val) && is_int(rhs_val)) {
        Type pointee_ty = resolve_expr_type(lhs);
        if (pointee_ty.kind == Type::Kind::Ptr || pointee_ty.kind == Type::Kind::PtrVolatile) {
          llvm::Value* zero = llvm::ConstantInt::get(rhs_val->getType(), 0);
          llvm::Value* neg = builder_->CreateSub(zero, rhs_val, "neg");
          llvm::Type* llvm_pointee = llvm_type(*pointee_ty.pointee);
          llvm::Value* indices[] = {neg};
          return builder_->CreateGEP(llvm_pointee, lhs_val, indices, "ptr_sub");
        }
        return lhs_val;
      }
      if (is_int(lhs_val) && is_int(rhs_val)) {
        return builder_->CreateSub(lhs_val, rhs_val, "subtmp");
      }
      return lhs_val;
    }
    case BinOp::Mul:
      if (is_int(lhs_val) && is_int(rhs_val))
        return builder_->CreateMul(lhs_val, rhs_val, "multmp");
      return lhs_val;
    case BinOp::Div:
      if (is_int(lhs_val) && is_int(rhs_val))
        return builder_->CreateSDiv(lhs_val, rhs_val, "divtmp");
      return lhs_val;
    case BinOp::Rem:
      if (is_int(lhs_val) && is_int(rhs_val))
        return builder_->CreateSRem(lhs_val, rhs_val, "remtmp");
      return lhs_val;
    case BinOp::Eq: {
      if (is_int(lhs_val) && is_int(rhs_val)) {
        llvm::Value* cmp = builder_->CreateICmpEQ(lhs_val, rhs_val, "cmpeq");
        return builder_->CreateZExt(cmp, i32, "bool_ext");
      }
      if (is_ptr(lhs_val) && is_ptr(rhs_val))
        return ptr_compare(llvm::CmpInst::ICMP_EQ, lhs_val, rhs_val);
      if (is_ptr(lhs_val) && is_int(rhs_val))
        return ptr_int_compare(llvm::CmpInst::ICMP_EQ, lhs_val, rhs_val);
      if (is_int(lhs_val) && is_ptr(rhs_val))
        return ptr_int_compare(llvm::CmpInst::ICMP_EQ, rhs_val, lhs_val);
      return lhs_val;
    }
    case BinOp::Neq: {
      if (is_int(lhs_val) && is_int(rhs_val)) {
        llvm::Value* cmp = builder_->CreateICmpNE(lhs_val, rhs_val, "cmpne");
        return builder_->CreateZExt(cmp, i32, "bool_ext");
      }
      if (is_ptr(lhs_val) && is_ptr(rhs_val))
        return ptr_compare(llvm::CmpInst::ICMP_NE, lhs_val, rhs_val);
      if (is_ptr(lhs_val) && is_int(rhs_val))
        return ptr_int_compare(llvm::CmpInst::ICMP_NE, lhs_val, rhs_val);
      if (is_int(lhs_val) && is_ptr(rhs_val))
        return ptr_int_compare(llvm::CmpInst::ICMP_NE, rhs_val, lhs_val);
      return lhs_val;
    }
    case BinOp::Lt: {
      if (is_int(lhs_val) && is_int(rhs_val)) {
        llvm::Value* cmp = builder_->CreateICmpSLT(lhs_val, rhs_val, "cmplt");
        return builder_->CreateZExt(cmp, i32, "bool_ext");
      }
      if (is_ptr(lhs_val) && is_ptr(rhs_val))
        return ptr_compare(llvm::CmpInst::ICMP_ULT, lhs_val, rhs_val);
      return lhs_val;
    }
    case BinOp::Gt: {
      if (is_int(lhs_val) && is_int(rhs_val)) {
        llvm::Value* cmp = builder_->CreateICmpSGT(lhs_val, rhs_val, "cmpgt");
        return builder_->CreateZExt(cmp, i32, "bool_ext");
      }
      if (is_ptr(lhs_val) && is_ptr(rhs_val))
        return ptr_compare(llvm::CmpInst::ICMP_UGT, lhs_val, rhs_val);
      return lhs_val;
    }
    case BinOp::Le: {
      if (is_int(lhs_val) && is_int(rhs_val)) {
        llvm::Value* cmp = builder_->CreateICmpSLE(lhs_val, rhs_val, "cmple");
        return builder_->CreateZExt(cmp, i32, "bool_ext");
      }
      if (is_ptr(lhs_val) && is_ptr(rhs_val))
        return ptr_compare(llvm::CmpInst::ICMP_ULE, lhs_val, rhs_val);
      return lhs_val;
    }
    case BinOp::Ge: {
      if (is_int(lhs_val) && is_int(rhs_val)) {
        llvm::Value* cmp = builder_->CreateICmpSGE(lhs_val, rhs_val, "cmpge");
        return builder_->CreateZExt(cmp, i32, "bool_ext");
      }
      if (is_ptr(lhs_val) && is_ptr(rhs_val))
        return ptr_compare(llvm::CmpInst::ICMP_UGE, lhs_val, rhs_val);
      return lhs_val;
    }
    case BinOp::And: {
      if (is_int(lhs_val) && is_int(rhs_val)) {
        llvm::Value* zero = llvm::ConstantInt::get(i32, 0);
        llvm::Value* l_b = builder_->CreateICmpNE(lhs_val, zero, "lbool");
        llvm::Value* r_b = builder_->CreateICmpNE(rhs_val, zero, "rbool");
        llvm::Value* andv = builder_->CreateAnd(l_b, r_b, "andtmp");
        return builder_->CreateZExt(andv, i32, "bool_ext");
      }
      return lhs_val;
    }
    case BinOp::Or: {
      if (is_int(lhs_val) && is_int(rhs_val)) {
        llvm::Value* zero = llvm::ConstantInt::get(i32, 0);
        llvm::Value* l_b = builder_->CreateICmpNE(lhs_val, zero, "lbool");
        llvm::Value* r_b = builder_->CreateICmpNE(rhs_val, zero, "rbool");
        llvm::Value* orv = builder_->CreateOr(l_b, r_b, "ortmp");
        return builder_->CreateZExt(orv, i32, "bool_ext");
      }
      return lhs_val;
    }
    case BinOp::BitAnd:
      if (is_int(lhs_val) && is_int(rhs_val))
        return builder_->CreateAnd(lhs_val, rhs_val, "andtmp");
      return lhs_val;
    case BinOp::BitOr:
      if (is_int(lhs_val) && is_int(rhs_val))
        return builder_->CreateOr(lhs_val, rhs_val, "ortmp");
      return lhs_val;
    case BinOp::BitXor:
      if (is_int(lhs_val) && is_int(rhs_val))
        return builder_->CreateXor(lhs_val, rhs_val, "xortmp");
      return lhs_val;
    case BinOp::Shl:
      if (is_int(lhs_val) && is_int(rhs_val))
        return builder_->CreateShl(lhs_val, rhs_val, "shltmp");
      return lhs_val;
    case BinOp::Shr:
      if (is_int(lhs_val) && is_int(rhs_val))
        return builder_->CreateLShr(lhs_val, rhs_val, "shrtmp");
      return lhs_val;
  }
  return lhs_val;
}

llvm::Value* LLVMBackend::ptr_compare(llvm::CmpInst::Predicate pred,
                                      llvm::Value* l, llvm::Value* r) {
  llvm::Type* i64 = builder_->getInt64Ty();
  llvm::Value* li = builder_->CreatePtrToInt(l, i64, "ptrtoint_l");
  llvm::Value* ri = builder_->CreatePtrToInt(r, i64, "ptrtoint_r");
  llvm::Value* cmp = builder_->CreateICmp(pred, li, ri, "ptrcmp");
  return builder_->CreateZExt(cmp, builder_->getInt32Ty(), "bool_ext");
}

llvm::Value* LLVMBackend::ptr_int_compare(llvm::CmpInst::Predicate pred,
                                          llvm::Value* l, llvm::Value* r) {
  llvm::Type* i64 = builder_->getInt64Ty();
  llvm::Value* li = builder_->CreatePtrToInt(l, i64, "ptrtoint_l");
  llvm::Value* ri = r;
  if (r->getType()->getIntegerBitWidth() != 64) {
    ri = builder_->CreateZExt(r, i64, "int_ext");
  }
  llvm::Value* cmp = builder_->CreateICmp(pred, li, ri, "ptrcmp");
  return builder_->CreateZExt(cmp, builder_->getInt32Ty(), "bool_ext");
}

// ---------------------------------------------------------------------------
// Inline asm string translation (mirrors codegen.rs::translate_asm_string)
// ---------------------------------------------------------------------------

std::string translate_asm_string(const std::string& code) {
  std::string out;
  size_t i = 0;
  while (i < code.size()) {
    if (code[i] == '%' && i + 1 < code.size()) {
      if (code[i + 1] == '%') {
        out.push_back('%');
        i += 2;
        continue;
      }
      if (code[i + 1] >= '0' && code[i + 1] <= '9') {
        size_t j = i + 1;
        while (j < code.size() && code[j] >= '0' && code[j] <= '9') ++j;
        out.push_back('$');
        out += code.substr(i + 1, j - i - 1);
        i = j;
        continue;
      }
      if (i + 2 < code.size() &&
          code[i + 2] >= '0' && code[i + 2] <= '9' &&
          (code[i + 1] == 'b' || code[i + 1] == 'w' || code[i + 1] == 'l' ||
           code[i + 1] == 'q' || code[i + 1] == 'h')) {
        size_t j = i + 2;
        while (j < code.size() && code[j] >= '0' && code[j] <= '9') ++j;
        out += "${";
        out += code.substr(i + 2, j - i - 2);
        out.push_back(':');
        out.push_back(code[i + 1]);
        out.push_back('}');
        i = j;
        continue;
      }
    }
    out.push_back(code[i]);
    ++i;
  }
  return out;
}

}  // namespace insanity
