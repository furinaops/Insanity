use logos::Logos;

#[derive(Logos, Debug, Clone, PartialEq)]
pub enum Token {
    #[token("ini")]
    Ini,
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

    #[regex("[0-9]+", |lex| lex.slice().parse::<i64>().ok())]
    Integer(i64),
    #[regex("[0-9]+\\.[0-9]+", |lex| lex.slice().parse::<f64>().ok())]
    Float(f64),
    #[regex(r#""[^"]*""#, |lex| {
        let s = lex.slice();
        Some(s[1..s.len()-1].to_string())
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
    #[token("&&")]
    And,
    #[token("||")]
    Or,

    #[regex(r"[ \t\n\r]+", logos::skip)]
    Whitespace,
    #[regex(r"//[^\n]*", logos::skip, allow_greedy = true)]
    Comment,
}

impl Token {
    pub fn description(&self) -> &'static str {
        match self {
            Token::Ini => "keyword 'ini'",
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
            Token::And => "'&&'",
            Token::Or => "'||'",
            Token::Whitespace => "whitespace",
            Token::Comment => "comment",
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
