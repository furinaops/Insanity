// Insanity custom IR — tokenizer and recursive-descent parser.
#include "insanity_ir/ir.h"

#include <cctype>
#include <cstdio>
#include <stdexcept>
#include <utility>

namespace insanity {
namespace {

// ---------------------------------------------------------------------------
// Tokenizer
// ---------------------------------------------------------------------------

enum class TokKind { Ident, Int, Float, Str, Punct, End };

struct Tok {
  TokKind kind = TokKind::End;
  std::string text;      // Ident/Str content
  long long intVal = 0;
  double floatVal = 0;
  char punct = 0;
  size_t line = 0;
  size_t col = 0;
};

class Lexer {
 public:
  explicit Lexer(const std::string& src) : src_(src) {}

  // Fills out a token; returns false at EOF. Any peeked token becomes stale
  // once the stream advances past it.
  bool next(Tok& tok) {
    peeked_ = false;
    while (true) {
      skipWs();
      if (pos_ >= src_.size()) {
        tok = Tok{};
        return false;
      }
      tok.line = line_;
      tok.col = col_;

      char c = src_[pos_];
      if (c == '/' && pos_ + 1 < src_.size() && src_[pos_ + 1] == '/') {
        while (pos_ < src_.size() && src_[pos_] != '\n') advance();
        continue;
      }
      if (c == '"') return lexString(tok);
      if (std::isdigit(static_cast<unsigned char>(c))) return lexNumber(tok);
      if (std::isalpha(static_cast<unsigned char>(c)) || c == '_') return lexIdent(tok);
      advance();
      tok.kind = TokKind::Punct;
      tok.punct = c;
      return true;
    }
  }

  // Peeks the next token without consuming it.
  void peek(Tok& tok) {
    if (peeked_) {
      tok = peekTok_;
      return;
    }
    size_t p = pos_, l = line_, c = col_;
    bool ok = next(peekTok_);
    afterPos_ = pos_;
    afterLine_ = line_;
    afterCol_ = col_;
    pos_ = p;
    line_ = l;
    col_ = c;
    peeked_ = true;
    if (!ok) peekTok_ = Tok{};
    tok = peekTok_;
  }

  // Accepts the peeked token (advances past it).
  void consume() {
    if (peeked_) {
      pos_ = afterPos_;
      line_ = afterLine_;
      col_ = afterCol_;
      peeked_ = false;
    }
  }

  // Peeks whether the next token is the given punctuation character.
  bool at(char c) {
    Tok t;
    peek(t);
    return t.kind == TokKind::Punct && t.punct == c;
  }

  bool atIdent(const std::string& s) {
    Tok t;
    peek(t);
    return t.kind == TokKind::Ident && t.text == s;
  }

 private:
  void advance() {
    if (pos_ >= src_.size()) return;
    if (src_[pos_] == '\n') {
      ++line_;
      col_ = 1;
    } else {
      ++col_;
    }
    ++pos_;
  }

  void skipWs() {
    while (pos_ < src_.size() &&
           (src_[pos_] == ' ' || src_[pos_] == '\t' || src_[pos_] == '\n' ||
            src_[pos_] == '\r')) {
      advance();
    }
  }

  bool lexIdent(Tok& tok) {
    size_t start = pos_;
    while (pos_ < src_.size() &&
           (std::isalnum(static_cast<unsigned char>(src_[pos_])) ||
            src_[pos_] == '_')) {
      advance();
    }
    tok.kind = TokKind::Ident;
    tok.text = src_.substr(start, pos_ - start);
    return true;
  }

  bool lexNumber(Tok& tok) {
    size_t start = pos_;
    bool isFloat = false;
    bool isHex = (src_[pos_] == '0' && pos_ + 1 < src_.size() &&
                  (src_[pos_ + 1] == 'x' || src_[pos_ + 1] == 'X'));
    if (isHex) {
      advance();
      advance();
      while (pos_ < src_.size() &&
             std::isxdigit(static_cast<unsigned char>(src_[pos_]))) advance();
      std::string text = src_.substr(start, pos_ - start);
      tok.kind = TokKind::Int;
      tok.intVal = static_cast<long long>(std::stoull(text, nullptr, 16));
      return true;
    }
    while (pos_ < src_.size() &&
           std::isdigit(static_cast<unsigned char>(src_[pos_]))) advance();
    if (pos_ < src_.size() && src_[pos_] == '.') {
      isFloat = true;
      advance();
      while (pos_ < src_.size() &&
             std::isdigit(static_cast<unsigned char>(src_[pos_]))) advance();
    }
    std::string text = src_.substr(start, pos_ - start);
    if (isFloat) {
      tok.kind = TokKind::Float;
      tok.floatVal = std::stod(text);
    } else {
      tok.kind = TokKind::Int;
      tok.intVal = std::stoll(text);
    }
    return true;
  }

  bool lexString(Tok& tok) {
    advance();  // opening quote
    std::string out;
    while (pos_ < src_.size() && src_[pos_] != '"') {
      char c = src_[pos_];
      if (c == '\\' && pos_ + 1 < src_.size()) {
        advance();
        char e = src_[pos_];
        switch (e) {
          case 'n': out.push_back('\n'); advance(); break;
          case 'r': out.push_back('\r'); advance(); break;
          case 't': out.push_back('\t'); advance(); break;
          case '0': out.push_back('\0'); advance(); break;
          case '\\': out.push_back('\\'); advance(); break;
          case '"': out.push_back('"'); advance(); break;
          case 'x': {
            advance();
            int v = 0;
            int n = 0;
            while (n < 2 && pos_ < src_.size() &&
                   std::isxdigit(static_cast<unsigned char>(src_[pos_]))) {
              char h = src_[pos_];
              v = v * 16 + (h >= 'a' ? h - 'a' + 10 : h >= 'A' ? h - 'A' + 10
                                                              : h - '0');
              advance();
              ++n;
            }
            out.push_back(static_cast<char>(v));
            break;
          }
          default:
            out.push_back('\\');
            out.push_back(e);
            advance();
            break;
        }
      } else {
        out.push_back(c);
        advance();
      }
    }
    if (pos_ < src_.size()) advance();  // closing quote
    tok.kind = TokKind::Str;
    tok.text = std::move(out);
    return true;
  }

  const std::string& src_;
  size_t pos_ = 0;
  size_t line_ = 1;
  size_t col_ = 1;
  size_t afterPos_ = 0;
  size_t afterLine_ = 1;
  size_t afterCol_ = 1;
  bool peeked_ = false;
  Tok peekTok_;
};

// ---------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------

class Parser {
 public:
  Parser(const std::string& src, Program& prog) : lex_(src), prog_(prog) {}

  void parse() {
    // module <name>
    expectIdent("module");
    Tok t;
    lex_.next(t);
    if (t.kind != TokKind::Ident) error("expected module name");
    prog_.moduleName = t.text;

    // freestanding <true|false>
    expectIdent("freestanding");
    expectBool(prog_.freestanding);

    while (true) {
      Tok tok;
      lex_.peek(tok);
      if (tok.kind == TokKind::End) break;
      if (tok.kind != TokKind::Ident) error("expected top-level item");
      if (tok.text == "type") {
        lex_.consume();
        parseStructDef();
      } else if (tok.text == "global") {
        lex_.consume();
        parseGlobal();
      } else if (tok.text == "fun") {
        lex_.consume();
        parseFunction();
      } else {
        error("unknown top-level item '" + tok.text + "'");
      }
    }
  }

 private:
  [[noreturn]] void error(const std::string& msg) {
    Tok t;
    lex_.peek(t);
    throw std::runtime_error("ir parse error at line " +
                             std::to_string(t.line) + ":" +
                             std::to_string(t.col) + ": " + msg);
  }

  void expectIdent(const std::string& s) {
    if (!lex_.atIdent(s)) error("expected '" + s + "'");
    lex_.consume();
  }

  void expectPunct(char c) {
    if (!lex_.at(c)) error(std::string("expected '") + c + "'");
    lex_.consume();
  }

  void expectBool(bool& out) {
    if (lex_.atIdent("true")) {
      out = true;
      lex_.consume();
    } else if (lex_.atIdent("false")) {
      out = false;
      lex_.consume();
    } else {
      error("expected 'true' or 'false'");
    }
  }

  Tok take() {
    Tok t;
    bool ok = lex_.next(t);
    if (!ok) error("unexpected end of file");
    return t;
  }

  // --- types ----------------------------------------------------------------

  Type parseType() {
    Tok t = take();
    if (t.kind != TokKind::Ident) error("expected type");
    Type ty;
    if (t.text == "int") ty.kind = Type::Kind::Int;
    else if (t.text == "i8") ty.kind = Type::Kind::I8;
    else if (t.text == "i16") ty.kind = Type::Kind::I16;
    else if (t.text == "i32") ty.kind = Type::Kind::I32;
    else if (t.text == "i64") ty.kind = Type::Kind::I64;
    else if (t.text == "u8") ty.kind = Type::Kind::U8;
    else if (t.text == "u16") ty.kind = Type::Kind::U16;
    else if (t.text == "u32") ty.kind = Type::Kind::U32;
    else if (t.text == "u64") ty.kind = Type::Kind::U64;
    else if (t.text == "usize") ty.kind = Type::Kind::Usize;
    else if (t.text == "float") ty.kind = Type::Kind::Float;
    else if (t.text == "f32") ty.kind = Type::Kind::F32;
    else if (t.text == "f64") ty.kind = Type::Kind::F64;
    else if (t.text == "str") ty.kind = Type::Kind::Str;
    else if (t.text == "bool") ty.kind = Type::Kind::Bool;
    else if (t.text == "char") ty.kind = Type::Kind::Char;
    else if (t.text == "mem") ty.kind = Type::Kind::Mem;
    else if (t.text == "void") ty.kind = Type::Kind::Void;
    else if (t.text == "ptr") {
      ty.kind = Type::Kind::Ptr;
      ty.pointee = std::make_shared<Type>(parseType());
    } else if (t.text == "ptrvolatile") {
      ty.kind = Type::Kind::PtrVolatile;
      ty.pointee = std::make_shared<Type>(parseType());
    } else if (t.text == "struct") {
      ty.kind = Type::Kind::Struct;
      Tok n = take();
      if (n.kind != TokKind::Ident) error("expected struct name");
      ty.name = n.text;
    } else if (t.text == "array") {
      ty.kind = Type::Kind::Array;
      ty.pointee = std::make_shared<Type>(parseType());
      Tok n = take();
      if (n.kind != TokKind::Int) error("expected array length");
      ty.arrayLen = static_cast<uint64_t>(n.intVal);
    } else {
      error("unknown type '" + t.text + "'");
    }
    return ty;
  }

  // --- expressions ----------------------------------------------------------

  std::shared_ptr<Expr> parseExpr() {
    Tok t = take();
    if (t.kind != TokKind::Ident) error("expected expression");
    auto e = std::make_shared<Expr>();

    if (t.text == "intlit") {
      e->kind = Expr::Kind::IntLit;
      Tok v = take();
      if (v.kind != TokKind::Int) error("expected integer literal");
      e->intVal = v.intVal;
    } else if (t.text == "floatlit") {
      e->kind = Expr::Kind::FloatLit;
      Tok v = take();
      if (v.kind != TokKind::Float) error("expected float literal");
      e->floatVal = v.floatVal;
    } else if (t.text == "strlit") {
      e->kind = Expr::Kind::StrLit;
      Tok v = take();
      if (v.kind != TokKind::Str) error("expected string literal");
      e->strVal = v.text;
    } else if (t.text == "boollit") {
      e->kind = Expr::Kind::BoolLit;
      expectBool(e->boolVal);
    } else if (t.text == "ident") {
      e->kind = Expr::Kind::Ident;
      Tok v = take();
      if (v.kind != TokKind::Ident) error("expected identifier");
      e->identVal = v.text;
    } else if (t.text == "addr") {
      e->kind = Expr::Kind::Addr;
      e->a = parseExpr();
    } else if (t.text == "deref") {
      e->kind = Expr::Kind::Deref;
      e->a = parseExpr();
    } else if (t.text == "not") {
      e->kind = Expr::Kind::Not;
      e->a = parseExpr();
    } else if (t.text == "bnot") {
      e->kind = Expr::Kind::BNot;
      e->a = parseExpr();
    } else if (t.text == "field") {
      e->kind = Expr::Kind::Field;
      e->a = parseExpr();
      Tok v = take();
      if (v.kind != TokKind::Ident) error("expected field name");
      e->strVal = v.text;
    } else if (t.text == "index") {
      e->kind = Expr::Kind::Index;
      e->a = parseExpr();
      e->b = parseExpr();
    } else if (t.text == "cast") {
      e->kind = Expr::Kind::Cast;
      e->a = parseExpr();
      e->castTy = parseType();
    } else if (t.text == "sizeof") {
      e->kind = Expr::Kind::SizeOf;
      e->castTy = parseType();
    } else if (t.text == "call") {
      e->kind = Expr::Kind::Call;
      Tok v = take();
      if (v.kind != TokKind::Ident) error("expected callee name");
      e->strVal = v.text;
      expectPunct('(');
      while (!lex_.at(')')) {
        e->args.push_back(parseExpr());
        if (lex_.at(',')) lex_.consume();
      }
      expectPunct(')');
    } else if (t.text == "binop") {
      e->kind = Expr::Kind::BinOp;
      e->op = parseBinOp();
      e->a = parseExpr();
      e->b = parseExpr();
    } else {
      error("unknown expression '" + t.text + "'");
    }

    // trailing result type: ':' <ty>
    expectPunct(':');
    e->ty = parseType();
    return e;
  }

  BinOp parseBinOp() {
    Tok t = take();
    if (t.kind != TokKind::Ident) error("expected binary operator");
    if (t.text == "add") return BinOp::Add;
    if (t.text == "sub") return BinOp::Sub;
    if (t.text == "mul") return BinOp::Mul;
    if (t.text == "div") return BinOp::Div;
    if (t.text == "rem") return BinOp::Rem;
    if (t.text == "eq") return BinOp::Eq;
    if (t.text == "neq") return BinOp::Neq;
    if (t.text == "lt") return BinOp::Lt;
    if (t.text == "gt") return BinOp::Gt;
    if (t.text == "le") return BinOp::Le;
    if (t.text == "ge") return BinOp::Ge;
    if (t.text == "and") return BinOp::And;
    if (t.text == "or") return BinOp::Or;
    if (t.text == "band") return BinOp::BitAnd;
    if (t.text == "bor") return BinOp::BitOr;
    if (t.text == "bxor") return BinOp::BitXor;
    if (t.text == "shl") return BinOp::Shl;
    if (t.text == "shr") return BinOp::Shr;
    error("unknown binary operator '" + t.text + "'");
  }

  // --- statements -----------------------------------------------------------

  std::vector<Stmt> parseBlock() {
    expectPunct('{');
    std::vector<Stmt> body;
    while (!lex_.at('}')) body.push_back(parseStmt());
    expectPunct('}');
    return body;
  }

  Stmt parseStmt() {
    Tok t = take();
    if (t.kind != TokKind::Ident) error("expected statement");
    Stmt s;
    if (t.text == "var") {
      s.kind = Stmt::Kind::Var;
      Tok n = take();
      if (n.kind != TokKind::Ident) error("expected variable name");
      s.varName = n.text;
      expectPunct(':');
      s.varTy = parseType();
      if (lex_.atIdent("static")) {
        lex_.consume();
        s.dynamic = false;
      } else if (lex_.atIdent("dynamic")) {
        lex_.consume();
        s.dynamic = true;
      } else {
        error("expected storage class 'static' or 'dynamic'");
      }
      if (lex_.at('=')) {
        lex_.consume();
        s.init = parseExpr();
      }
      expectPunct(';');
    } else if (t.text == "print") {
      s.kind = Stmt::Kind::Print;
      expectPunct('(');
      while (!lex_.at(')')) {
        s.args.push_back(parseExpr());
        if (lex_.at(',')) lex_.consume();
      }
      expectPunct(')');
      expectPunct(';');
    } else if (t.text == "if") {
      s.kind = Stmt::Kind::If;
      expectPunct('(');
      s.cond = parseExpr();
      expectPunct(')');
      s.thenBlock = parseBlock();
      if (lex_.atIdent("else")) {
        lex_.consume();
        s.elseStmt = std::make_shared<Stmt>(parseStmt());
      }
    } else if (t.text == "block") {
      s.kind = Stmt::Kind::Block;
      s.block = parseBlock();
    } else if (t.text == "return") {
      s.kind = Stmt::Kind::Return;
      if (!lex_.at(';')) s.retVal = parseExpr();
      expectPunct(';');
    } else if (t.text == "assign") {
      s.kind = Stmt::Kind::Assign;
      s.target = parseExpr();
      expectPunct('=');
      s.value = parseExpr();
      expectPunct(';');
    } else if (t.text == "asm") {
      s.kind = Stmt::Kind::Asm;
      if (lex_.atIdent("volatile")) {
        lex_.consume();
        s.asmVolatile = true;
      }
      expectPunct('(');
      Tok code = take();
      if (code.kind != TokKind::Str) error("expected asm code string");
      s.asmCode = code.text;
      expectPunct(')');
      if (lex_.at(':')) {
        lex_.consume();
        parseOperands(s.asmOutputs);
        if (lex_.at(':')) {
          lex_.consume();
          parseOperands(s.asmInputs);
        }
      }
      expectPunct(';');
    } else if (t.text == "while") {
      s.kind = Stmt::Kind::While;
      expectPunct('(');
      s.cond = parseExpr();
      expectPunct(')');
      s.block = parseBlock();
    } else if (t.text == "loop") {
      s.kind = Stmt::Kind::Loop;
      s.block = parseBlock();
    } else if (t.text == "break") {
      s.kind = Stmt::Kind::Break;
      expectPunct(';');
    } else if (t.text == "memalloc") {
      s.kind = Stmt::Kind::MemAlloc;
      Tok n = take();
      if (n.kind != TokKind::Ident) error("expected allocation target");
      s.allocTarget = n.text;
      s.allocSize = parseExpr();
      if (lex_.atIdent("B")) { lex_.consume(); s.unit = 'B'; }
      else if (lex_.atIdent("K")) { lex_.consume(); s.unit = 'K'; }
      else if (lex_.atIdent("M")) { lex_.consume(); s.unit = 'M'; }
      else if (lex_.atIdent("G")) { lex_.consume(); s.unit = 'G'; }
      expectPunct(';');
    } else if (t.text == "memfree") {
      s.kind = Stmt::Kind::MemFree;
      while (lex_.at('!')) {
        lex_.consume();
        ++s.priority;
      }
      expectPunct('<');
      while (true) {
        Tok n = take();
        if (n.kind != TokKind::Ident) error("expected free target");
        s.freeTargets.push_back(n.text);
        if (lex_.at(',')) {
          lex_.consume();
        } else {
          break;
        }
      }
      expectPunct('>');
      expectPunct(';');
    } else if (t.text == "expr") {
      s.kind = Stmt::Kind::ExprStmt;
      s.expr = parseExpr();
      expectPunct(';');
    } else {
      error("unknown statement '" + t.text + "'");
    }
    return s;
  }

  void parseOperands(std::vector<Operand>& out) {
    // may be empty (next token is ':' or ';')
    Tok peek;
    lex_.peek(peek);
    if (!(peek.kind == TokKind::Str)) return;
    while (true) {
      Tok c = take();
      if (c.kind != TokKind::Str) error("expected asm constraint string");
      Operand op;
      op.constraint = c.text;
      expectPunct('(');
      op.expr = parseExpr();
      expectPunct(')');
      out.push_back(std::move(op));
      if (lex_.at(',')) {
        lex_.consume();
      } else {
        break;
      }
    }
  }

  // --- top-level items ------------------------------------------------------

  void parseStructDef() {
    Tok n = take();
    if (n.kind != TokKind::Ident) error("expected struct name");
    StructDef def;
    def.name = n.text;
    if (lex_.atIdent("packed")) {
      lex_.consume();
      def.packed = true;
    }
    expectPunct('{');
    while (!lex_.at('}')) {
      if (lex_.atIdent("field")) {
        lex_.consume();
        Field f;
        Tok fn = take();
        if (fn.kind != TokKind::Ident) error("expected field name");
        f.name = fn.text;
        f.ty = parseType();
        def.fields.push_back(std::move(f));
      } else {
        error("expected 'field' in struct body");
      }
    }
    expectPunct('}');
    prog_.structs.push_back(std::move(def));
  }

  void parseGlobal() {
    Tok n = take();
    if (n.kind != TokKind::Ident) error("expected global name");
    Global g;
    g.name = n.text;
    expectPunct(':');
    g.ty = parseType();
    if (lex_.at('=')) {
      lex_.consume();
      g.init = parseExpr();
    }
    parseAttrs(g.section, g.align, g.used);
    expectPunct(';');
    prog_.globals.push_back(std::move(g));
  }

  void parseAttrs(std::optional<std::string>& section, std::optional<unsigned>& align, bool& used) {
    while (true) {
      if (lex_.atIdent("section")) {
        lex_.consume();
        Tok s = take();
        if (s.kind != TokKind::Str) error("expected section name string");
        section = s.text;
      } else if (lex_.atIdent("align")) {
        lex_.consume();
        Tok a = take();
        if (a.kind != TokKind::Int) error("expected alignment value");
        align = static_cast<unsigned>(a.intVal);
      } else if (lex_.atIdent("used")) {
        lex_.consume();
        used = true;
      } else {
        break;
      }
    }
  }

  void parseFunction() {
    Tok n = take();
    if (n.kind != TokKind::Ident) error("expected function name");
    Function f;
    f.name = n.text;
    expectPunct('(');
    while (!lex_.at(')')) {
      if (lex_.atIdent("param")) {
        lex_.consume();
        Param p;
        Tok pn = take();
        if (pn.kind != TokKind::Ident) error("expected parameter name");
        p.name = pn.text;
        expectPunct(':');
        p.ty = parseType();
        f.params.push_back(std::move(p));
        if (lex_.at(',')) lex_.consume();
      } else {
        error("expected 'param' in parameter list");
      }
    }
    expectPunct(')');
    expectPunct(':');
    f.ret = parseType();
    if (lex_.atIdent("interrupt")) { lex_.consume(); f.interrupt = true; }
    if (lex_.atIdent("naked")) { lex_.consume(); f.naked = true; }
    {
      std::optional<std::string> section;
      std::optional<unsigned> align;  // parsed but not used for functions today
      bool used = false;
      parseAttrs(section, align, used);
      f.section = section;
      f.used = used;
    }
    f.body = parseBlock();
    prog_.funcs.push_back(std::move(f));
  }

  Lexer lex_;
  Program& prog_;
};

}  // namespace

// ---------------------------------------------------------------------------
// Type::toString
// ---------------------------------------------------------------------------

std::string Type::toString() const {
  switch (kind) {
    case Kind::Int: return "int";
    case Kind::I8: return "i8";
    case Kind::I16: return "i16";
    case Kind::I32: return "i32";
    case Kind::I64: return "i64";
    case Kind::U8: return "u8";
    case Kind::U16: return "u16";
    case Kind::U32: return "u32";
    case Kind::U64: return "u64";
    case Kind::Usize: return "usize";
    case Kind::Float: return "float";
    case Kind::F32: return "f32";
    case Kind::F64: return "f64";
    case Kind::Str: return "str";
    case Kind::Bool: return "bool";
    case Kind::Char: return "char";
    case Kind::Mem: return "mem";
    case Kind::Void: return "void";
    case Kind::Ptr: return "ptr " + pointee->toString();
    case Kind::PtrVolatile: return "ptrvolatile " + pointee->toString();
    case Kind::Struct: return "struct " + name;
    case Kind::Array: return "array " + pointee->toString() + " " + std::to_string(arrayLen);
  }
  return "?";
}

std::string binOpToString(BinOp op) {
  switch (op) {
    case BinOp::Add: return "add";
    case BinOp::Sub: return "sub";
    case BinOp::Mul: return "mul";
    case BinOp::Div: return "div";
    case BinOp::Rem: return "rem";
    case BinOp::Eq: return "eq";
    case BinOp::Neq: return "neq";
    case BinOp::Lt: return "lt";
    case BinOp::Gt: return "gt";
    case BinOp::Le: return "le";
    case BinOp::Ge: return "ge";
    case BinOp::And: return "and";
    case BinOp::Or: return "or";
    case BinOp::BitAnd: return "band";
    case BinOp::BitOr: return "bor";
    case BinOp::BitXor: return "bxor";
    case BinOp::Shl: return "shl";
    case BinOp::Shr: return "shr";
  }
  return "?";
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

Program parseIrText(const std::string& src) {
  Program prog;
  Parser parser(src, prog);
  parser.parse();
  return prog;
}

}  // namespace insanity
