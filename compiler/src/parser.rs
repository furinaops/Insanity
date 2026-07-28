pub(crate) mod lexer {
    pub use crate::lexer::*;
}

#[allow(unused)]
#[rustfmt::skip]
include!(concat!(env!("OUT_DIR"), "/parser.rs"));
