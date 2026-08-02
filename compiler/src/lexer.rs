use logos::Logos;

#[derive(Logos, Debug, Clone, PartialEq)]
pub enum Token {
    #[token("ini")]
    Ini,
    #[token("fun")]
    Fun,
    #[token("return")]
    Return,
    #[token("set")]
    Set,
    #[token("var")]
    Var,
    #[token("type")]
    Type,
    #[token("static")]
    Static,
    #[token("dynamic")]
    Dynamic,
    #[token("mem")]
    Mem,
    #[token("alloc")]
    Alloc,
    #[token("free")]
    Free,
    #[token("if")]
    If,
    #[token("else")]
    Else,
    #[token("print")]
    Print,
    #[token("asm")]
    Asm,
    #[token("while")]
    While,
    #[token("loop")]
    Loop,
    #[token("volatile")]
    Volatile,
    #[token("break")]
    Break,
    #[token("struct")]
    Struct,
    #[token("use")]
    Use,
    #[token("as")]
    As,
    #[token("with")]
    With,
    #[token("sizeof")]
    Sizeof,
    #[token("#")]
    Hash,
    #[token(".")]
    Dot,

    #[regex("0x[0-9a-fA-F]+", |lex| i64::from_str_radix(&lex.slice()[2..], 16).ok())]
    #[regex("[0-9]+", |lex| lex.slice().parse::<i64>().ok())]
    Integer(i64),
    #[regex("[0-9]+\\.[0-9]+", |lex| lex.slice().parse::<f64>().ok())]
    Float(f64),
    #[regex(r#""[^"]*""#, |lex| {
        let s = lex.slice();
        Some(unescape_string(&s[1..s.len()-1]))
    })]
    String(String),
    #[regex("true|false", |lex| lex.slice().parse::<bool>().ok())]
    Bool(bool),

    #[regex("[a-zA-Z_][a-zA-Z0-9_]*", |lex| lex.slice().to_string())]
    Ident(String),

    #[token("<<")]
    LShift,
    #[token(">>")]
    RShift,
    #[token("!")]
    Bang,
    #[token("=")]
    Assign,
    #[token(":")]
    Colon,
    #[token(";")]
    Semicol,
    #[token(",")]
    Comma,
    #[token("(")]
    LParen,
    #[token(")")]
    RParen,
    #[token("{")]
    LBrace,
    #[token("}")]
    RBrace,
    #[token("[")]
    LBracket,
    #[token("]")]
    RBracket,
    #[token("==")]
    EqEq,
    #[token("!=")]
    NotEq,
    #[token("<")]
    Lt,
    #[token(">")]
    Gt,
    #[token("<=")]
    Le,
    #[token(">=")]
    Ge,
    #[token("+")]
    Plus,
    #[token("-")]
    Minus,
    #[token("*")]
    Star,
    #[token("/")]
    Slash,
    #[token("%")]
    Percent,
    #[token("&&")]
    And,
    #[token("||")]
    Or,
    #[token("&")]
    Ampersand,
    #[token("|")]
    Pipe,
    #[token("^")]
    Caret,
    #[token("~")]
    Tilde,

    #[regex(r"[ \t\n\r]+", logos::skip)]
    Whitespace,
    #[regex(r"//[^\n]*", logos::skip, allow_greedy = true)]
    Comment,
}

impl Token {
    pub fn description(&self) -> &'static str {
        match self {
            Token::Ini => "keyword 'ini'",
            Token::Fun => "keyword 'fun'",
            Token::Return => "keyword 'return'",
            Token::Set => "keyword 'set'",
            Token::Var => "keyword 'var'",
            Token::Type => "keyword 'type'",
            Token::Static => "keyword 'static'",
            Token::Dynamic => "keyword 'dynamic'",
            Token::Mem => "keyword 'mem'",
            Token::Alloc => "keyword 'alloc'",
            Token::Free => "keyword 'free'",
            Token::If => "keyword 'if'",
            Token::Else => "keyword 'else'",
            Token::Print => "keyword 'print'",
            Token::Asm => "keyword 'asm'",
            Token::While => "keyword 'while'",
            Token::Loop => "keyword 'loop'",
            Token::Volatile => "keyword 'volatile'",
            Token::Break => "keyword 'break'",
            Token::Use => "keyword 'use'",
            Token::Struct => "keyword 'struct'",
            Token::As => "keyword 'as'",
            Token::With => "keyword 'with'",
            Token::Hash => "'#'",
            Token::Dot => "'.'",
            Token::Integer(_) => "integer literal",
            Token::Float(_) => "float literal",
            Token::String(_) => "string literal",
            Token::Bool(_) => "boolean literal",
            Token::Ident(_) => "identifier",
            Token::LShift => "'<<'",
            Token::RShift => "'>>'",
            Token::Bang => "'!'",
            Token::Assign => "'='",
            Token::Colon => "':'",
            Token::Semicol => "';'",
            Token::Comma => "','",
            Token::LParen => "'('",
            Token::RParen => "')'",
            Token::LBrace => "'{'",
            Token::RBrace => "'}'",
            Token::LBracket => "'['",
            Token::RBracket => "']'",
            Token::EqEq => "'=='",
            Token::NotEq => "'!='",
            Token::Lt => "'<'",
            Token::Gt => "'>'",
            Token::Le => "'<='",
            Token::Ge => "'>='",
            Token::Plus => "'+'",
            Token::Minus => "'-'",
            Token::Star => "'*'",
            Token::Slash => "'/'",
            Token::Percent => "'%'",
            Token::And => "'&&'",
            Token::Or => "'||'",
            Token::Ampersand => "'&'",
            Token::Pipe => "'|'",
            Token::Caret => "'^'",
            Token::Tilde => "'~'",
            Token::Whitespace => "whitespace",
            Token::Comment => "comment",
            Token::Sizeof => "keyword 'sizeof'",
        }
    }
}

pub type Spanned<Tok, Loc, Error> = Result<(Loc, Tok, Loc), Error>;

pub struct TokenStream<'input> {
    lexer: logos::Lexer<'input, Token>,
}

impl<'input> TokenStream<'input> {
    pub fn new(source: &'input str) -> Self {
        Self {
            lexer: Token::lexer(source),
        }
    }

    pub fn source(&self) -> &'input str {
        self.lexer.source()
    }
}

impl<'input> Iterator for TokenStream<'input> {
    type Item = Spanned<Token, usize, ()>;

    fn next(&mut self) -> Option<Self::Item> {
        let result = self.lexer.next()?;
        match result {
            Ok(token) => {
                let span = self.lexer.span();
                Some(Ok((span.start, token, span.end)))
            }
            Err(e) => Some(Err(e)),
        }
    }
}

fn unescape_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('0') => out.push('\0'),
            Some('\\') => out.push('\\'),
            Some('"') => out.push('"'),
            Some('x') => {
                let mut hex = String::new();
                for _ in 0..2 {
                    if let Some(&h) = chars.peek() {
                        if h.is_ascii_hexdigit() {
                            hex.push(h);
                            chars.next();
                        }
                    }
                }
                if let Ok(v) = u8::from_str_radix(&hex, 16) {
                    out.push(v as char);
                }
            }
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}
