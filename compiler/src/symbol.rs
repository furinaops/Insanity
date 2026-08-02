use super::ast::{Type, VarKind};
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct Symbol {
    pub ty: Type,
    pub kind: VarKind,
    pub mem_allocated: bool,
    pub return_ty: Option<Type>,
}

impl Symbol {
    pub fn new_var(ty: Type, kind: VarKind) -> Self {
        Self { ty, kind, mem_allocated: false, return_ty: None }
    }

    pub fn new_func(ty: Type) -> Self {
        Self { ty: Type::Void, kind: VarKind::Static, mem_allocated: false, return_ty: Some(ty) }
    }
}

#[derive(Debug)]
pub struct SymbolTable {
    scopes: Vec<HashMap<String, Symbol>>,
}

impl SymbolTable {
    pub fn new() -> Self {
        Self {
            scopes: vec![HashMap::new()],
        }
    }

    pub fn enter_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    pub fn exit_scope(&mut self) {
        self.scopes.pop();
    }

    pub fn declare(&mut self, name: &str, symbol: Symbol) -> Result<(), String> {
        if let Some(scope) = self.scopes.last_mut() {
            if scope.contains_key(name) {
                return Err(format!("duplicate variable '{}'", name));
            }
            scope.insert(name.to_string(), symbol);
        }
        Ok(())
    }

    pub fn lookup(&self, name: &str) -> Option<&Symbol> {
        for scope in self.scopes.iter().rev() {
            if let Some(sym) = scope.get(name) {
                return Some(sym);
            }
        }
        None
    }

    pub fn lookup_mut(&mut self, name: &str) -> Option<&mut Symbol> {
        for scope in self.scopes.iter_mut().rev() {
            if scope.contains_key(name) {
                return scope.get_mut(name);
            }
        }
        None
    }
}
