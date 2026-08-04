// Insanity custom IR — LLVM lowering backend.
//
// Faithful C++ port of compiler/src/codegen.rs: lowers the parsed IR
// (insanity::Program) to LLVM IR using the LLVM C++ API, then optionally
// emits an object file for the native target.
#pragma once

#include "insanity_ir/ir.h"

#include "llvm/IR/IRBuilder.h"

#include <memory>
#include <string>
#include <unordered_map>
#include <vector>

namespace llvm {
class BasicBlock;
class Function;
class LLVMContext;
class Module;
class Type;
class Value;
}  // namespace llvm

namespace insanity {

class LLVMBackend {
 public:
  explicit LLVMBackend(bool freestanding);
  ~LLVMBackend();
  LLVMBackend(const LLVMBackend&) = delete;
  LLVMBackend& operator=(const LLVMBackend&) = delete;

  // Lowers the whole program into the module. Returns false and fills
  // `err` on LLVM verification failure.
  bool compile(const Program& prog, std::string& err);

  // Prints the module as textual LLVM IR.
  std::string emit_ir() const;

  // Writes a native object file. Returns false and fills `err` on failure.
  bool emit_object(const std::string& path, std::string& err) const;

 private:
  struct StructInfo {
    std::vector<Field> fields;
    llvm::Type* llvm_type = nullptr;
  };

  struct VariableInfo {
    llvm::Value* ptr = nullptr;
    Type ty;
    bool dynamic = false;
  };

  llvm::Type* llvm_type(const Type& ty);
  llvm::Value* cast_int_to_type(llvm::Value* val, llvm::Type* target);
  llvm::Value* compile_cast(llvm::Value* val, llvm::Type* target_ty, const Type& target);

  void declare_function(const Function& f);
  void compile_function_body(const Function& f);
  void finish_function_body(const Type& return_ty);

  void enter_scope();
  void exit_scope();
  VariableInfo* lookup_variable(const std::string& name);
  void declare_variable(const std::string& name, VariableInfo info);

  void compile_stmt(const Stmt& stmt);
  void compile_return(const Expr* value);
  void compile_asm(const std::string& code, bool volatile_,
                   const std::vector<Operand>& outputs,
                   const std::vector<Operand>& inputs);
  void compile_while(const Expr& condition, const std::vector<Stmt>& body);
  void compile_loop(const std::vector<Stmt>& body);
  void compile_break();
  void compile_var_decl(const std::string& name, const Type& ty, bool dynamic,
                        const Expr* init);
  llvm::Value* build_alloca(const Type& ty, const std::string& name);
  void compile_print(const std::vector<std::shared_ptr<Expr>>& args);
  void compile_if(const Expr& condition, const std::vector<Stmt>& then_block,
                  const Stmt* else_stmt);
  void compile_mem_alloc(const std::string& target, const Expr& size, char unit);
  void compile_mem_free(const std::vector<std::string>& targets);
  void compile_assign(const Expr& target, const Expr& value);

  llvm::Value* compile_target_ptr(const Expr& target);
  bool resolve_target_type(const Expr& target, Type& out);
  Type resolve_expr_type(const Expr& expr);
  bool resolve_field_type(const Expr& expr, const std::string& field, Type& out);
  llvm::Value* compile_field_ptr(const Expr& base, const std::string& field);
  llvm::Value* gep_field(llvm::Value* base_ptr, const Type& base_ty,
                         const std::string& field);

  llvm::Value* compile_expr(const Expr& expr);
  llvm::Value* compile_binary_op(const Expr& lhs, BinOp op, const Expr& rhs);
  llvm::Value* ptr_compare(llvm::CmpInst::Predicate pred, llvm::Value* l,
                           llvm::Value* r);
  llvm::Value* ptr_int_compare(llvm::CmpInst::Predicate pred, llvm::Value* l,
                               llvm::Value* r);

  // Constant (global initializer) path. Returns null when the expression is
  // not a compile-time constant (caller then falls back to zero init).
  llvm::Constant* compile_global_init(const Expr& expr);

  static bool is_int(const llvm::Value* v);
  static bool is_float(const llvm::Value* v);
  static bool is_ptr(const llvm::Value* v);

  std::unique_ptr<llvm::LLVMContext> context_;
  std::unique_ptr<llvm::Module> module_;
  std::unique_ptr<llvm::IRBuilder<>> builder_;
  std::vector<std::unordered_map<std::string, VariableInfo>> variables_;
  llvm::Function* current_function_ = nullptr;
  llvm::Function* print_fn_ = nullptr;
  llvm::Function* malloc_fn_ = nullptr;
  llvm::Function* free_fn_ = nullptr;
  bool freestanding_;
  bool terminated_ = false;
  std::vector<llvm::BasicBlock*> loop_exits_;
  std::unordered_map<std::string, StructInfo> struct_map_;
  std::unordered_map<std::string, Type> func_returns_;
};

// Convert GCC-style inline asm operand syntax to LLVM's (see codegen.rs).
std::string translate_asm_string(const std::string& code);

}  // namespace insanity
