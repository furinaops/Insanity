use super::ast::*;

pub fn prepend_attr(stmt: Stmt, attr: Attribute) -> Stmt {
    match stmt {
        Stmt::FunDecl(mut f) => { f.attributes.insert(0, attr); Stmt::FunDecl(f) }
        Stmt::VarDecl { span, name, ty, init, mut attributes } => { attributes.insert(0, attr); Stmt::VarDecl { span, name, ty, init, attributes } }
        Stmt::StructDef { span, name, fields, mut attributes } => { attributes.insert(0, attr); Stmt::StructDef { span, name, fields, attributes } }
        _ => stmt,
    }
}
