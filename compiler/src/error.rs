use super::ast::Span;

#[derive(Debug, Clone)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone)]
pub struct Diagnostic {
    pub severity: Severity,
    pub span: Span,
    pub message: String,
}

impl Diagnostic {
    pub fn error(span: Span, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            span,
            message: message.into(),
        }
    }

    pub fn warning(span: Span, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Warning,
            span,
            message: message.into(),
        }
    }

    pub fn pretty_print(&self, source: &str) -> String {
        let (start, end) = self.span;
        if start >= source.len() || end > source.len() {
            return format!("  error: {}\n", self.message);
        }

        let line_start = source[..start].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let line_end = source[start..].find('\n').map(|i| start + i).unwrap_or(source.len());
        let line_num = source[..start].matches('\n').count() + 1;
        let col = start - line_start + 1;

        let severity_str = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };

        let line = &source[line_start..line_end];
        let underline_len = (end - start).max(1);
        let underline = format!("{:indent$}{}", "", "^".repeat(underline_len), indent = (col - 1));

        format!(
            "  {}: {}\n   --> line {}:{}\n    |\n  {} | {}\n    | {}\n",
            severity_str, self.message, line_num, col, line_num, line, underline,
        )
    }
}
