// Insanity custom IR — data structures.
// This is the in-house, typed intermediate representation that the C++
// backend lowers to LLVM IR. The text format is described in docs/CUSTOM_IR.md.
#pragma once

#include <cstdint>
#include <memory>
#include <optional>
#include <string>
#include <vector>

namespace insanity {

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

struct Type {
  enum class Kind {
    Int, I8, I16, I32, I64, U8, U16, U32, U64, Usize,
    Float, F32, F64,
    Str, Bool, Char, Mem, Void,
    Ptr, PtrVolatile, Struct, Array,
  };

  Kind kind = Kind::Void;
  std::string name;                     // struct name (Kind::Struct)
  std::shared_ptr<Type> pointee;        // Ptr/PtrVolatile/Array element
  uint64_t arrayLen = 0;                // Array length

  bool isInteger() const {
    switch (kind) {
      case Kind::Int: case Kind::I8: case Kind::I16: case Kind::I32:
      case Kind::I64: case Kind::U8: case Kind::U16: case Kind::U32:
      case Kind::U64: case Kind::Usize: case Kind::Char: case Kind::Bool:
        return true;
      default:
        return false;
    }
  }

  bool isFloat() const {
    return kind == Kind::Float || kind == Kind::F32 || kind == Kind::F64;
  }

  bool isPointer() const {
    return kind == Kind::Str || kind == Kind::Mem ||
           kind == Kind::Ptr || kind == Kind::PtrVolatile;
  }

  bool isUnsigned() const {
    switch (kind) {
      case Kind::U8: case Kind::U16: case Kind::U32: case Kind::U64:
      case Kind::Usize:
        return true;
      default:
        return false;
    }
  }

  int bitWidth() const {
    switch (kind) {
      case Kind::Int: case Kind::I32: case Kind::U32: case Kind::Bool: return 32;
      case Kind::I8: case Kind::U8: case Kind::Char: return 8;
      case Kind::I16: case Kind::U16: return 16;
      case Kind::I64: case Kind::U64: case Kind::Usize: return 64;
      case Kind::Float: case Kind::F32: return 32;
      case Kind::F64: return 64;
      default: return 0;
    }
  }

  std::string toString() const;
};

// ---------------------------------------------------------------------------
// Expressions
// ---------------------------------------------------------------------------

enum class BinOp {
  Add, Sub, Mul, Div, Rem,
  Eq, Neq, Lt, Gt, Le, Ge,
  And, Or,
  BitAnd, BitOr, BitXor,
  Shl, Shr,
};

std::string binOpToString(BinOp op);

struct Expr {
  enum class Kind {
    IntLit, FloatLit, StrLit, BoolLit, Ident,
    Addr, Deref, Not, BNot,
    Field, Index, Cast, SizeOf, Call, BinOp,
  };

  Kind kind = Kind::Ident;
  Type ty;                              // resolved result type

  long long intVal = 0;                 // IntLit
  double floatVal = 0;                  // FloatLit
  std::string strVal;                   // StrLit / Field name / call name
  bool boolVal = false;                 // BoolLit
  std::string identVal;                 // Ident name

  std::shared_ptr<Expr> a;              // first operand
  std::shared_ptr<Expr> b;              // second operand (Index, BinOp)
  Type castTy;                          // Cast target / SizeOf arg
  BinOp op = BinOp::Add;                // BinOp
  std::vector<std::shared_ptr<Expr>> args;  // Call args
};

// ---------------------------------------------------------------------------
// Statements
// ---------------------------------------------------------------------------

struct Operand {
  std::string constraint;
  std::shared_ptr<Expr> expr;
};

struct Stmt {
  enum class Kind {
    Var, Print, If, Block, Return, Assign, Asm,
    While, Loop, Break, MemAlloc, MemFree, ExprStmt,
  };

  Kind kind = Kind::Block;

  // Var
  std::string varName;
  Type varTy;
  bool dynamic = false;                 // storage class: true = dynamic
  std::shared_ptr<Expr> init;

  // Print / Call shared arg list
  std::vector<std::shared_ptr<Expr>> args;

  // If
  std::shared_ptr<Expr> cond;
  std::vector<Stmt> thenBlock;
  std::shared_ptr<Stmt> elseStmt;       // Block or If (else-if chain)

  // Block / While / Loop
  std::vector<Stmt> block;

  // Return
  std::shared_ptr<Expr> retVal;

  // Assign
  std::shared_ptr<Expr> target;
  std::shared_ptr<Expr> value;

  // Asm
  std::string asmCode;
  bool asmVolatile = false;
  std::vector<Operand> asmOutputs;
  std::vector<Operand> asmInputs;

  // MemAlloc
  std::string allocTarget;
  std::shared_ptr<Expr> allocSize;
  char unit = 'B';

  // MemFree
  uint8_t priority = 0;
  std::vector<std::string> freeTargets;

  // ExprStmt
  std::shared_ptr<Expr> expr;
};

// ---------------------------------------------------------------------------
// Program
// ---------------------------------------------------------------------------

struct Field {
  std::string name;
  Type ty;
};

struct StructDef {
  std::string name;
  bool packed = false;
  std::vector<Field> fields;
};

struct Global {
  std::string name;
  Type ty;
  std::shared_ptr<Expr> init;
  std::optional<std::string> section;
  std::optional<unsigned> align;
  bool used = false;
};

struct Param {
  std::string name;
  Type ty;
};

struct Function {
  std::string name;
  std::vector<Param> params;
  Type ret;
  std::vector<Stmt> body;
  bool interrupt = false;
  bool naked = false;
  std::optional<std::string> section;
  bool used = false;
};

struct Program {
  std::string moduleName = "insanity_program";
  bool freestanding = false;
  std::vector<StructDef> structs;
  std::vector<Global> globals;
  std::vector<Function> funcs;
};

// Parse the textual custom IR into a Program.
Program parseIrText(const std::string& source);

}  // namespace insanity
