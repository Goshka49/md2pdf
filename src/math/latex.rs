//! LaTeX formulas to Typst formulas.
//!
//! What is written is only made of names from `commands.txt`, escaped characters
//! and string literals: nothing of the document is copied as it is. Then
//! [`verify`] reads the result as Typst does, and refuses all that a formula has
//! no use for.

use std::collections::HashMap;
use std::sync::LazyLock;

use typst::syntax::{parse_math, SyntaxKind as Typst, SyntaxNode as TypstNode};

use crate::escape::{escape_string, is_newline};

/// Longest formula, in bytes.
const MAX_LENGTH: usize = 10_000;

/// Longest result, in bytes.
const MAX_RESULT: usize = 200_000;

/// Levels of a formula. Typst refuses a document with too many, counted with the
/// lists and quotes around it.
const MAX_DEPTH: usize = 24;

/// Boxes inside each other. Each one is laid out as a formula of its own, several
/// times.
const MAX_BOXES: usize = 3;

/// Commands that make a box.
const BOXES: &[&str] = &[
    "phantom", "hphantom", "vphantom", "smash", "mathclap", "mathllap", "mathrlap", "boxed",
    "fbox", "colorbox",
];

/// Braces and binomials inside each other: Typst lays out the content of each one
/// more than once, so the time doubles at each level.
const MAX_COSTLY: usize = 6;

/// Commands whose content is laid out more than once.
const COSTLY: &[&str] = &[
    "overbrace",
    "underbrace",
    "overbracket",
    "underbracket",
    "binom",
    "dbinom",
    "tbinom",
];

/// Formula ready for `formula` in `math.typ`.
#[derive(Debug, Clone, PartialEq)]
pub struct Formula {
    pub code: String,
    /// Number given by `\tag{...}`.
    pub tag: Option<String>,
}

type Result<T> = std::result::Result<T, String>;

/// How a command is read. See `commands.txt`.
#[derive(Debug, Clone, Copy)]
enum Command {
    Symbol(&'static str),
    Space(&'static str),
    Skip,
    Call(&'static str, u8),
    Arrow(&'static str),
    Rest(&'static str),
    Infix(&'static str),
    Before(&'static str),
    Text(&'static str),
    Size(&'static str),
    /// Read by name.
    Special,
    /// Defines other commands: a small text could become a huge formula.
    Macro,
}

/// Commands that need more than a name.
const SPECIAL: &[&str] = &[
    "left",
    "begin",
    "sqrt",
    "color",
    "textcolor",
    "colorbox",
    "substack",
    "hspace",
    "tag",
    "label",
    "hline",
];

const MACROS: &[&str] = &[
    "def",
    "gdef",
    "edef",
    "let",
    "newcommand",
    "newcommand*",
    "renewcommand",
    "renewcommand*",
    "providecommand",
    "providecommand*",
    "newenvironment",
    "renewenvironment",
    "DeclareMathOperator",
    "DeclareMathOperator*",
];

/// Signs that have their own negation.
const NEGATIONS: &[(&str, &str)] = &[
    ("=", "eq.not"),
    ("<", "lt.not"),
    (">", "gt.not"),
    ("in", "in.not"),
    ("equiv", "equiv.not"),
    ("approx", "approx.not"),
    ("tilde.op", "tilde.not"),
    ("subset", "subset.not"),
    ("subset.eq", "subset.eq.not"),
    ("supset", "supset.not"),
    ("supset.eq", "supset.eq.not"),
    ("exists", "exists.not"),
];

static COMMANDS: LazyLock<HashMap<&'static str, Command>> = LazyLock::new(|| {
    let text = include_str!("../../templates/math/commands.txt");
    let lines = text.lines().filter(|l| !l.starts_with("//"));
    let mut commands: HashMap<_, _> = lines.filter_map(command).collect();
    commands.extend(SPECIAL.iter().map(|name| (*name, Command::Special)));
    commands.extend(MACROS.iter().map(|name| (*name, Command::Macro)));
    // A backslash and a space.
    commands.insert("", Command::Symbol("med"));
    commands
});

fn command(line: &'static str) -> Option<(&'static str, Command)> {
    let mut parts = line.splitn(3, ' ');
    let (kind, name) = (parts.next()?, parts.next()?);
    let value = parts.next().unwrap_or_default();
    let command = match kind {
        "sym" => Command::Symbol(value),
        "space" => Command::Space(value),
        "skip" => Command::Skip,
        "1" => Command::Call(value, 1),
        "2" => Command::Call(value, 2),
        "arrow" => Command::Arrow(value),
        "rest" => Command::Rest(value),
        "infix" => Command::Infix(value),
        "before" => Command::Before(value),
        "text" => Command::Text(value),
        "size" => Command::Size(value),
        _ => return None,
    };
    Some((name, command))
}

/// What the rows of an environment become.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Rows {
    /// Cells of this function.
    Matrix(&'static str),
    /// The same, with an argument that describes the columns.
    Array,
    Cases(&'static str),
    /// Lines aligned at each `&`.
    Aligned,
}

/// Environments, and whether they have an argument.
const ENVIRONMENTS: &[(&str, Rows, bool)] = &[
    ("matrix", Rows::Matrix("texmatrix"), false),
    ("pmatrix", Rows::Matrix("texpmatrix"), false),
    ("bmatrix", Rows::Matrix("texbmatrix"), false),
    ("Bmatrix", Rows::Matrix("texBmatrix"), false),
    ("vmatrix", Rows::Matrix("texvmatrix"), false),
    ("Vmatrix", Rows::Matrix("texVmatrix"), false),
    ("smallmatrix", Rows::Matrix("texsmallmatrix"), false),
    ("array", Rows::Array, true),
    ("subarray", Rows::Array, true),
    ("cases", Rows::Cases("texcases"), false),
    ("rcases", Rows::Cases("texrcases"), false),
    ("dcases", Rows::Cases("texdcases"), false),
    ("drcases", Rows::Cases("texdrcases"), false),
    ("aligned", Rows::Aligned, false),
    ("alignedat", Rows::Aligned, true),
    ("align", Rows::Aligned, false),
    ("align*", Rows::Aligned, false),
    ("alignat", Rows::Aligned, true),
    ("alignat*", Rows::Aligned, true),
    ("split", Rows::Aligned, false),
    ("eqnarray", Rows::Aligned, false),
    ("eqnarray*", Rows::Aligned, false),
    ("equation", Rows::Aligned, false),
    ("equation*", Rows::Aligned, false),
    ("gather", Rows::Aligned, false),
    ("gather*", Rows::Aligned, false),
    ("gathered", Rows::Aligned, false),
    ("multline", Rows::Aligned, false),
    ("multline*", Rows::Aligned, false),
];

/// Environments that can say how they are placed beside the text: `[t]`.
const PLACED: &[&str] = &["aligned", "alignedat", "gathered", "array", "subarray"];

/// Translates a formula. The error says what is wrong with it.
pub fn convert(latex: &str) -> Result<Formula> {
    if latex.len() > MAX_LENGTH {
        return Err(format!("it has more than {MAX_LENGTH} characters"));
    }
    let mut reader = Reader {
        latex,
        tokens: tokens(latex),
        at: 0,
        rows: true,
        depth: 0,
        boxes: 0,
        costly: 0,
        tag: None,
    };
    let code = match reader.whole_environment() {
        // Its lines are those of the formula.
        Some(code) => code?,
        None => join(&reader.pieces(Stop::End)?),
    };
    if code.len() > MAX_RESULT {
        return Err("it is too long".to_string());
    }
    verify(&code)?;
    Ok(Formula {
        code,
        tag: reader.tag,
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Token<'l> {
    Open,
    Close,
    /// `&`
    Cell,
    /// `\\`, with its height.
    Row,
    /// `^`
    Above,
    /// `_`
    Below,
    Prime,
    Dollar,
    Space,
    /// Name after the backslash. Empty for a backslash and a space.
    Command(&'l str),
    Char(char),
}

/// Cuts a formula in tokens, each with its place. Comments are dropped.
fn tokens(latex: &str) -> Vec<(Token<'_>, usize)> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(c) = latex[at..].chars().next() {
        let start = at;
        at += c.len_utf8();
        let token = match c {
            '{' => Token::Open,
            '}' => Token::Close,
            '&' => Token::Cell,
            '^' => Token::Above,
            '_' => Token::Below,
            '\'' => Token::Prime,
            '$' => Token::Dollar,
            '%' => {
                at += latex[at..].find('\n').unwrap_or(latex.len() - at);
                continue;
            }
            '\\' => {
                let name = command_name(&latex[at..]);
                at += name.len();
                if name == "\\" {
                    at += row_height(&latex[at..]);
                    Token::Row
                } else {
                    Token::Command(name.trim())
                }
            }
            c if c.is_whitespace() => Token::Space,
            c => Token::Char(c),
        };
        out.push((token, start));
    }
    out
}

/// Name of the command at the start of the text: letters, or one character.
fn command_name(text: &str) -> &str {
    let letters = text.bytes().take_while(u8::is_ascii_alphabetic).count();
    if letters == 0 {
        let length = text.chars().next().map_or(0, char::len_utf8);
        return &text[..length];
    }
    let starred = text.get(..letters + 1).filter(|name| name.ends_with('*'));
    let known = starred.filter(|name| COMMANDS.contains_key(name));
    known.unwrap_or(&text[..letters])
}

/// Length of the `*` and `[2pt]` that can follow a line break.
fn row_height(text: &str) -> usize {
    let star = usize::from(text.starts_with('*'));
    let rest = &text[star..];
    let height = || {
        let inner = rest.trim_start().strip_prefix('[')?;
        // No length is longer: the text is not searched up to its end each time.
        let end = inner.bytes().take(20).position(|b| b == b']')?;
        ems(inner[..end].trim())?;
        Some(rest.len() - inner.len() + end + 1)
    };
    star + height().unwrap_or(0)
}

/// Where a part of a formula ends.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Stop {
    End,
    /// `}`
    Brace,
    /// `]`
    Bracket,
    /// `$`
    Dollar,
    /// `\right`
    Right,
    /// `\end`
    Environment,
}

impl Stop {
    fn is(self, token: Token) -> bool {
        match self {
            Stop::End => false,
            Stop::Brace => token == Token::Close,
            Stop::Bracket => token == Token::Char(']'),
            Stop::Dollar => token == Token::Dollar,
            Stop::Right => token == Token::Command("right"),
            Stop::Environment => token == Token::Command("end"),
        }
    }

    fn missing(self) -> String {
        let text = match self {
            Stop::End => "it cannot be read",
            Stop::Brace => "missing }",
            Stop::Bracket => "missing ]",
            Stop::Dollar => "missing $",
            Stop::Right => r"\left without \right",
            Stop::Environment => r"\begin without \end",
        };
        text.to_string()
    }
}

/// Part of a formula with what is attached to it.
#[derive(Debug, Default, Clone)]
struct Atom {
    base: String,
    primes: usize,
    below: Option<String>,
    above: Option<String>,
}

impl Atom {
    fn new(base: impl Into<String>) -> Self {
        Self {
            base: base.into(),
            ..Default::default()
        }
    }

    /// Adds what follows `^` or `_`.
    fn attach(&mut self, script: String, is_above: bool) -> Result<()> {
        // `^\prime` is `'`.
        let primes = script.split(' ').filter(|s| *s == "prime").count();
        if is_above && script.split(' ').count() == primes {
            self.primes += primes;
            return Ok(());
        }
        let place = if is_above {
            &mut self.above
        } else {
            &mut self.below
        };
        if place.is_some() {
            return Err("two ^ or two _ on the same symbol: braces are missing".to_string());
        }
        *place = Some(script);
        Ok(())
    }

    fn render(&self) -> String {
        let mut args = Vec::new();
        let part = |name, value: &Option<String>| Some(format!("{name}: {}", value.as_ref()?));
        args.extend(part("b", &self.below));
        args.extend(part("t", &self.above));
        if self.primes > 0 {
            args.push(format!("tr: primes(#{})", self.primes));
        }
        if args.is_empty() {
            self.base.clone()
        } else {
            format!("attach({}, {})", self.base, args.join(", "))
        }
    }
}

#[derive(Debug, Clone)]
enum Piece {
    Atom(Atom),
    /// `&`
    Cell,
    /// `\\`
    Row,
    /// `\hline`
    Line,
}

struct Reader<'l> {
    latex: &'l str,
    tokens: Vec<(Token<'l>, usize)>,
    at: usize,
    /// `&` and `\\` have a meaning here.
    rows: bool,
    depth: usize,
    boxes: usize,
    costly: usize,
    tag: Option<String>,
}

impl<'l> Reader<'l> {
    fn peek(&self) -> Option<Token<'l>> {
        self.tokens.get(self.at).map(|(token, _)| *token)
    }

    fn next(&mut self) -> Option<Token<'l>> {
        let token = self.peek();
        self.at += usize::from(token.is_some());
        token
    }

    fn skip_spaces(&mut self) {
        while self.peek() == Some(Token::Space) {
            self.at += 1;
        }
    }

    /// Place in the text of the next token.
    fn offset(&self) -> usize {
        self.tokens.get(self.at).map_or(self.latex.len(), |t| t.1)
    }

    /// Goes one level down, for the time of a function.
    fn deeper<T>(&mut self, read: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.depth >= MAX_DEPTH {
            return Err(format!("it has more than {MAX_DEPTH} levels"));
        }
        self.depth += 1;
        let result = read(self);
        self.depth -= 1;
        result
    }

    /// Reads with another meaning of `&` and `\\`.
    fn with_rows<T>(&mut self, rows: bool, read: impl FnOnce(&mut Self) -> T) -> T {
        let outer = std::mem::replace(&mut self.rows, rows);
        let result = read(self);
        self.rows = outer;
        result
    }

    /// Reads up to the end of a group, and consumes this end.
    fn group(&mut self, stop: Stop) -> Result<Vec<Piece>> {
        let pieces = self.pieces(stop)?;
        self.next();
        Ok(pieces)
    }

    /// Reads up to the end of a group.
    fn pieces(&mut self, stop: Stop) -> Result<Vec<Piece>> {
        self.deeper(|r| {
            let mut out = Vec::new();
            while let Some(token) = r.peek() {
                if stop.is(token) {
                    return Ok(out);
                }
                r.step(stop, &mut out)?;
            }
            if stop == Stop::End {
                Ok(out)
            } else {
                Err(stop.missing())
            }
        })
    }

    /// Reads what is left of a group, or of a cell.
    fn rest(&mut self, stop: Stop) -> Result<String> {
        self.deeper(|r| {
            let mut out = Vec::new();
            while let Some(token) = r.peek() {
                let is_cell = r.rows && matches!(token, Token::Cell | Token::Row);
                if stop.is(token) || is_cell {
                    break;
                }
                r.step(stop, &mut out)?;
            }
            Ok(join(&out))
        })
    }

    /// Reads one element, and adds it to those before, which it can change.
    fn step(&mut self, stop: Stop, out: &mut Vec<Piece>) -> Result<()> {
        let Some(token) = self.next() else {
            return Ok(());
        };
        let base = match token {
            Token::Space => return Ok(()),
            Token::Cell | Token::Row if !self.rows => return Ok(()),
            Token::Cell => {
                out.push(Piece::Cell);
                return Ok(());
            }
            Token::Row => {
                out.push(Piece::Row);
                return Ok(());
            }
            Token::Prime => {
                last_atom(out).primes += 1;
                return Ok(());
            }
            Token::Above | Token::Below => {
                let script = self.argument()?.ok_or("nothing after ^ or _")?;
                return last_atom(out).attach(script, token == Token::Above);
            }
            Token::Char(c) if c.is_ascii_digit() => self.number(c),
            Token::Command(name) => match self.modifier(name, stop, out)? {
                Some(base) => base,
                None => return Ok(()),
            },
            token => self.single(token)?,
        };
        out.push(Piece::Atom(Atom::new(base)));
        Ok(())
    }

    /// Digits that follow each other are one number.
    fn number(&mut self, first: char) -> String {
        let mut number = first.to_string();
        while let Some(Token::Char(c)) = self.peek() {
            let next = self.tokens.get(self.at + 1).map(|t| t.0);
            let is_digit = |t| matches!(t, Some(Token::Char(c)) if c.is_ascii_digit());
            // A point can also end the sentence.
            if !c.is_ascii_digit() && !(c == '.' && !number.contains('.') && is_digit(next)) {
                break;
            }
            number.push(c);
            self.next();
        }
        number
    }

    /// Command that can change what is around. Returns what it adds, if any.
    fn modifier(
        &mut self,
        name: &'l str,
        stop: Stop,
        out: &mut Vec<Piece>,
    ) -> Result<Option<String>> {
        Ok(match (COMMANDS.get(name), name) {
            (Some(Command::Rest(function)), _) => Some(format!("{function}({})", self.rest(stop)?)),
            (Some(Command::Infix(function)), _) => {
                let is_limit = |p: &Piece| !matches!(p, Piece::Atom(_));
                let start = out.iter().rposition(is_limit).map_or(0, |at| at + 1);
                let before = join(&out.split_off(start));
                Some(format!("{function}({before}, {})", self.rest(stop)?))
            }
            (Some(Command::Before(function)), _) => {
                let atom = last_atom(out);
                atom.base = format!("{function}({})", atom.base);
                None
            }
            (Some(Command::Skip), _) => None,
            (_, "color") => {
                let color = self.color()?;
                Some(format!("texcolor(#\"{color}\", {})", self.rest(stop)?))
            }
            (_, "hline") => {
                if self.rows {
                    out.push(Piece::Line);
                }
                None
            }
            (_, "label") => {
                self.raw_argument(name)?;
                None
            }
            (_, "tag") => {
                let tag = self.raw_argument(name)?.replace(is_newline, " ");
                let tag = tag.trim_matches(['{', '}', '$', ' ']).to_string();
                if self.tag.replace(tag).is_some() {
                    return Err(r"two \tag".to_string());
                }
                None
            }
            _ => Some(self.command(name)?),
        })
    }

    /// Element made of one token or one group.
    fn single(&mut self, token: Token<'l>) -> Result<String> {
        match token {
            Token::Open => {
                let pieces = self.with_rows(false, |r| r.group(Stop::Brace))?;
                Ok(ordinary(&pieces))
            }
            Token::Command(name) => self.command(name),
            Token::Char('#') => Err("unexpected #".to_string()),
            Token::Char(c) => Ok(character(c)),
            Token::Close => Err("unexpected }".to_string()),
            Token::Dollar => Err("$ inside a formula".to_string()),
            _ => Err("it cannot be read".to_string()),
        }
    }

    /// Next argument: a group, a command or a character. `None` if there is
    /// nothing.
    fn argument(&mut self) -> Result<Option<String>> {
        self.skip_spaces();
        let Some(token) = self.peek() else {
            return Ok(None);
        };
        let is_end = matches!(
            token,
            Token::Close | Token::Cell | Token::Row | Token::Above | Token::Below | Token::Prime
        );
        if is_end {
            return Ok(None);
        }
        self.next();
        self.deeper(|r| r.single(token)).map(Some)
    }

    fn argument_of(&mut self, name: &str) -> Result<String> {
        let argument = self.argument()?;
        argument.ok_or_else(|| format!("\\{name} without its argument"))
    }

    /// `[...]`
    fn option(&mut self) -> Result<Option<String>> {
        self.skip_spaces();
        if self.peek() != Some(Token::Char('[')) {
            return Ok(None);
        }
        self.next();
        let pieces = self.with_rows(false, |r| r.group(Stop::Bracket))?;
        Ok(Some(join(&pieces)))
    }

    /// Argument as it is written, without its braces.
    fn raw_argument(&mut self, name: &str) -> Result<&'l str> {
        self.skip_spaces();
        if self.peek() != Some(Token::Open) {
            return Err(format!("\\{name} without its argument"));
        }
        self.next();
        let start = self.offset();
        let mut depth = 0usize;
        while let Some(token) = self.peek() {
            let end = self.offset();
            self.next();
            match token {
                Token::Open => depth += 1,
                Token::Close if depth == 0 => return Ok(self.latex[start..end].trim()),
                Token::Close => depth -= 1,
                _ => {}
            }
        }
        Err(Stop::Brace.missing())
    }

    /// `[model]{color}`, as `#rrggbb`.
    fn color(&mut self) -> Result<String> {
        self.skip_spaces();
        let mut model = None;
        if self.peek() == Some(Token::Char('[')) {
            let start = self.offset() + 1;
            while !matches!(self.peek(), None | Some(Token::Char(']'))) {
                self.next();
            }
            model = Some(self.latex[start..self.offset()].trim());
            self.next();
        }
        hex(model, self.raw_argument("color")?)
    }

    /// Command that does not change what is around.
    fn command(&mut self, name: &str) -> Result<String> {
        let (boxes, costly) = (self.boxes, self.costly);
        self.boxes += usize::from(BOXES.contains(&name));
        self.costly += usize::from(COSTLY.contains(&name));
        if self.boxes > MAX_BOXES || self.costly > MAX_COSTLY {
            return Err(format!("too many \\{name} inside each other"));
        }
        let result = self.known(name);
        (self.boxes, self.costly) = (boxes, costly);
        result
    }

    fn known(&mut self, name: &str) -> Result<String> {
        let Some(command) = COMMANDS.get(name).copied() else {
            return Err(format!("unknown command \\{}", shown(name)));
        };
        Ok(match command {
            Command::Symbol(symbol) => symbol.to_string(),
            Command::Space(width) => format!("texspace(#\"{width}\")"),
            Command::Skip => "zws".to_string(),
            Command::Call(function, _) if function.starts_with("texoperator") => {
                let start = self.at;
                // The name of an operator is a word.
                match self.raw_argument(name) {
                    Ok(text) if is_words(text) => format!("{function}({})", string(text)),
                    _ => {
                        self.at = start;
                        format!("{function}({})", self.argument_of(name)?)
                    }
                }
            }
            Command::Call("texnot", _) => {
                let argument = self.argument_of(name)?;
                let sign = NEGATIONS.iter().find(|(sign, _)| *sign == argument);
                sign.map_or(format!("texnot({argument})"), |(_, not)| not.to_string())
            }
            Command::Call(function, count) => {
                let args: Result<Vec<_>> = (0..count).map(|_| self.argument_of(name)).collect();
                format!("{function}({})", args?.join(", "))
            }
            Command::Arrow(function) => {
                let below = self.option()?;
                let above = self.argument_of(name)?;
                let below = below.map_or_else(String::new, |below| format!(", {below}"));
                format!("{function}({above}{below})")
            }
            Command::Text(function) => {
                self.skip_spaces();
                let content = match self.next() {
                    Some(Token::Open) => self.deeper(Self::text)?,
                    Some(Token::Char(c)) => string(&c.to_string()),
                    _ => return Err(format!("\\{name} without its argument")),
                };
                format!("{function}({content})")
            }
            Command::Size(value) => {
                let (size, class) = value.split_once(' ').unwrap_or((value, "normal"));
                let delimiter = self.delimiter(name)?;
                format!("texbig(#\"{size}\", #\"{class}\", {delimiter})")
            }
            Command::Special => self.special(name)?,
            Command::Macro => return Err(format!("\\{name} is not supported")),
            Command::Rest(_) | Command::Infix(_) | Command::Before(_) => {
                return Err(format!("\\{name} without braces around it"))
            }
        })
    }

    fn special(&mut self, name: &str) -> Result<String> {
        Ok(match name {
            "left" => {
                let left = self.delimiter(name)?;
                let pieces = self.with_rows(false, |r| r.group(Stop::Right))?;
                let right = self.delimiter("right")?;
                format!("lr({left} {} {right})", join(&pieces))
            }
            "begin" => {
                let (name, rows, argument) = self.environment_start()?;
                self.environment(name, rows, argument)?
            }
            "sqrt" => match self.option()? {
                Some(index) => format!("root({index}, {})", self.argument_of(name)?),
                None => format!("sqrt({})", self.argument_of(name)?),
            },
            "textcolor" | "colorbox" => {
                let color = self.color()?;
                let function = if name == "colorbox" {
                    "texcolorbox"
                } else {
                    "texcolor"
                };
                format!("{function}(#\"{color}\", {})", self.argument_of(name)?)
            }
            "substack" => {
                self.skip_spaces();
                if self.next() != Some(Token::Open) {
                    return Err(r"\substack without its argument".to_string());
                }
                join(&self.with_rows(true, |r| r.group(Stop::Brace))?)
            }
            "hspace" => {
                let width = self.raw_argument(name)?;
                let width = ems(width).ok_or_else(|| format!("wrong width {}", shown(width)))?;
                format!("texspace(#\"{width}\")")
            }
            _ => return Err(format!("\\{name} cannot be there")),
        })
    }

    /// What follows `\left` or `\big`.
    fn delimiter(&mut self, name: &str) -> Result<String> {
        self.skip_spaces();
        let braces = self.peek() == Some(Token::Open);
        if braces {
            self.next();
        }
        let delimiter = match self.next() {
            Some(Token::Char('.')) => "zws".to_string(),
            Some(Token::Char('<')) => "chevron.l".to_string(),
            Some(Token::Char('>')) => "chevron.r".to_string(),
            Some(Token::Char('|')) => "|".to_string(),
            Some(Token::Char(c)) if c != '#' => character(c),
            Some(Token::Command("lvert" | "rvert" | "vert")) => "|".to_string(),
            Some(Token::Command("lVert" | "rVert" | "Vert" | "|")) => "‖".to_string(),
            Some(Token::Command(symbol)) => match COMMANDS.get(symbol) {
                Some(Command::Symbol(symbol)) => symbol.to_string(),
                _ => return Err(format!("\\{} is not a delimiter", shown(symbol))),
            },
            _ => return Err(format!("no delimiter after \\{name}")),
        };
        if braces && self.next() != Some(Token::Close) {
            return Err(format!("no delimiter after \\{name}"));
        }
        Ok(delimiter)
    }

    /// Environment with aligned lines, if there is nothing else in the formula.
    fn whole_environment(&mut self) -> Option<Result<String>> {
        self.skip_spaces();
        if self.next() == Some(Token::Command("begin")) {
            if let Ok((name, Rows::Aligned, argument)) = self.environment_start() {
                let code = self.aligned(name, argument);
                self.skip_spaces();
                if self.peek().is_none() {
                    return Some(code);
                }
            }
        }
        self.at = 0;
        self.depth = 0;
        self.boxes = 0;
        self.costly = 0;
        self.tag = None;
        None
    }

    /// Name after `\begin`, and what it stands for.
    fn environment_start(&mut self) -> Result<(&'static str, Rows, bool)> {
        let name = self.raw_argument("begin")?;
        let known = ENVIRONMENTS.iter().find(|(known, ..)| *known == name);
        if PLACED.contains(&name) {
            self.skip_position();
        }
        known
            .copied()
            .ok_or_else(|| format!("unknown environment {}", shown(name)))
    }

    /// `[t]`, `[c]` or `[b]`, which changes nothing here.
    fn skip_position(&mut self) {
        let start = self.at;
        self.skip_spaces();
        let [open, place, close] = [self.next(), self.next(), self.next()];
        let is_position = open == Some(Token::Char('['))
            && matches!(place, Some(Token::Char('t' | 'c' | 'b')))
            && close == Some(Token::Char(']'));
        if !is_position {
            self.at = start;
        }
    }

    /// Content of an environment, and its `\end`.
    fn content(&mut self, name: &str) -> Result<Vec<Piece>> {
        let missing = || format!("\\begin{{{name}}} without its \\end{{{name}}}");
        let pieces = self.with_rows(true, |r| r.group(Stop::Environment));
        let is_missing = |e: &String| *e == Stop::Environment.missing();
        let pieces = pieces.map_err(|e| if is_missing(&e) { missing() } else { e })?;
        if self.raw_argument("end")? != name {
            return Err(missing());
        }
        Ok(pieces)
    }

    /// Content of an environment whose lines are those of the formula.
    fn aligned(&mut self, name: &str, argument: bool) -> Result<String> {
        if argument {
            self.raw_argument(name)?;
        }
        let mut pieces = self.content(name)?;
        while matches!(pieces.last(), Some(Piece::Row)) {
            pieces.pop();
        }
        Ok(join(&pieces))
    }

    fn environment(&mut self, name: &str, rows: Rows, argument: bool) -> Result<String> {
        let argument = if argument {
            self.raw_argument(name)?
        } else {
            ""
        };
        // Lines, their cells and what these hold.
        let mut lines: Vec<Vec<Vec<Piece>>> = vec![vec![Vec::new()]];
        let mut rules = Vec::new();
        for piece in self.content(name)? {
            let count = lines.len();
            let line = &mut lines[count - 1];
            match piece {
                Piece::Row => lines.push(vec![Vec::new()]),
                Piece::Line => rules.push((count - 1).to_string()),
                Piece::Cell => line.push(Vec::new()),
                atom => line
                    .last_mut()
                    .into_iter()
                    .for_each(|c| c.push(atom.clone())),
            }
        }
        // The last line break ends the last line.
        let is_empty = |line: &Vec<Vec<Piece>>| line.iter().all(Vec::is_empty);
        if lines.len() > 1 && lines.last().is_some_and(is_empty) {
            lines.pop();
        }
        let join_lines = |cells: &str, by: &str| {
            let line = |line: &Vec<Vec<Piece>>| {
                let line: Vec<String> = line.iter().map(|cell| join(cell)).collect();
                line.join(cells)
            };
            let lines: Vec<String> = lines.iter().map(line).collect();
            lines.join(by)
        };
        Ok(match rows {
            Rows::Matrix(function) => format!("{function}({};)", join_lines(", ", "; ")),
            Rows::Cases(function) => format!("{function}({})", join_lines("&quad ", ", ")),
            Rows::Aligned => format!("texaligned({};)", join_lines(" & ", "; ")),
            Rows::Array => {
                let columns = columns(argument)?;
                let rules = rules.join(" ");
                let lines = join_lines(", ", "; ");
                format!("texarray(#\"{columns}\", #\"{rules}\" ; {lines};)")
            }
        })
    }

    /// Content of `\text{...}`, whose spaces count, up to its end.
    fn text(&mut self) -> Result<String> {
        let mut parts: Vec<String> = Vec::new();
        let mut plain = String::new();
        let flush = |plain: &mut String, parts: &mut Vec<String>| {
            if !plain.is_empty() {
                parts.push(string(&std::mem::take(plain)));
            }
        };
        loop {
            let start = self.offset();
            let token = self.next().ok_or_else(|| Stop::Brace.missing())?;
            let code = match token {
                Token::Close => break,
                Token::Open => self.deeper(Self::text)?,
                Token::Dollar => join(&self.with_rows(false, |r| r.group(Stop::Dollar))?),
                Token::Command(c @ ("_" | "&" | "#" | "%" | "$" | "{" | "}")) => {
                    plain.push_str(c);
                    continue;
                }
                Token::Space | Token::Row | Token::Command("" | "," | ";" | ":" | "space") => {
                    if !plain.ends_with(' ') {
                        plain.push(' ');
                    }
                    continue;
                }
                Token::Command(name) => self.command(name)?,
                Token::Char('~') => {
                    plain.push('\u{a0}');
                    continue;
                }
                Token::Char(_) | Token::Cell | Token::Above | Token::Below | Token::Prime => {
                    plain.extend(self.latex[start..].chars().next());
                    continue;
                }
            };
            flush(&mut plain, &mut parts);
            parts.push(code);
        }
        flush(&mut plain, &mut parts);
        Ok(join_parts(&parts))
    }
}

/// Last symbol, to attach something to it.
fn last_atom(out: &mut Vec<Piece>) -> &mut Atom {
    if !matches!(out.last(), Some(Piece::Atom(_))) {
        out.push(Piece::Atom(Atom::new("zws")));
    }
    match out.last_mut() {
        Some(Piece::Atom(atom)) => atom,
        _ => unreachable!("the last piece is an atom"),
    }
}

/// Content of `{...}`. `{,}` is the decimal comma: no space follows it.
fn ordinary(pieces: &[Piece]) -> String {
    if let [Piece::Atom(atom)] = pieces {
        let marks = ["\\,", "\\;", "=", "+", "−", "<", ">", "colon"];
        if marks.contains(&atom.base.as_str()) {
            return format!("class(#\"normal\", {})", atom.render());
        }
    }
    join(pieces)
}

/// Columns of an array, such as `lc|r`.
fn columns(text: &str) -> Result<String> {
    let columns: String = text.split_whitespace().collect();
    let known = |c| matches!(c, 'l' | 'c' | 'r' | '|');
    if !columns.contains(['l', 'c', 'r']) || !columns.chars().all(known) {
        return Err(format!("array columns {}", shown(text)));
    }
    Ok(columns)
}

fn is_words(text: &str) -> bool {
    let is_word = |c: char| c.is_alphanumeric() || matches!(c, ' ' | '-');
    !text.is_empty() && text.chars().all(is_word)
}

/// A character that Typst reads as itself, whatever is around.
fn character(c: char) -> String {
    match c {
        c if c.is_ascii_alphanumeric() => c.to_string(),
        '=' | '<' | '>' | '+' | '!' | '?' | '.' => c.to_string(),
        '-' => "−".to_string(),
        '*' => "ast".to_string(),
        ':' => "colon".to_string(),
        '|' => "texbar".to_string(),
        '~' => "space.nobreak".to_string(),
        c if c.is_ascii_punctuation() => format!("\\{c}"),
        c => format!("\\u{{{:x}}}", u32::from(c)),
    }
}

fn string(text: &str) -> String {
    format!("\"{}\"", escape_string(&text.replace(is_newline, " ")))
}

/// Writes pieces one after the other. Nothing is a character without width, as
/// the arguments of Typst cannot be empty.
fn join(pieces: &[Piece]) -> String {
    let parts: Vec<String> = pieces
        .iter()
        .map(|piece| match piece {
            Piece::Atom(atom) => atom.render(),
            Piece::Cell => "&".to_string(),
            Piece::Row => "\\ ".to_string(),
            Piece::Line => "zws".to_string(),
        })
        .collect();
    join_parts(&parts)
}

/// Beside a text, Typst shows the spaces: there, the parts are separated by an
/// empty comment.
fn join_parts(parts: &[String]) -> String {
    let is_text = |part: &str| part.contains('"');
    let mut out = String::new();
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            let beside_text = is_text(&parts[i - 1]) || is_text(part);
            out.push_str(if beside_text { COMMENT } else { " " });
        }
        out.push_str(part);
    }
    if out.is_empty() {
        out.push_str("zws");
    }
    out
}

const COMMENT: &str = "/**/";

/// Start of a text of the document, for a message.
fn shown(text: &str) -> String {
    const MAX: usize = 40;
    let clean = |c: char| if c.is_control() { ' ' } else { c };
    let mut short: String = text.chars().take(MAX).map(clean).collect();
    if short.len() < text.len() {
        short.push_str("...");
    }
    short
}

/// A LaTeX length in em.
fn ems(text: &str) -> Option<f64> {
    /// Beyond, the page has no room for it.
    const MAX: f64 = 100.0;
    let unit_at = text.find(|c: char| c.is_ascii_alphabetic())?;
    let (number, unit) = text.split_at(unit_at);
    let number: f64 = number.trim().parse().ok()?;
    // A formula has 10 or 11 points.
    let size = match unit.trim() {
        "em" => 1.0,
        "ex" => 0.43,
        "mu" => 1.0 / 18.0,
        "pt" => 0.1,
        "mm" => 0.2845,
        "cm" => 2.845,
        "in" => 7.227,
        _ => return None,
    };
    let width = number * size;
    (width.is_finite() && width.abs() <= MAX).then(|| (width * 1000.0).round() / 1000.0)
}

/// Colors that LaTeX knows by name.
const COLORS: &[(&str, &str)] = &[
    ("red", "#ff0000"),
    ("green", "#00b300"),
    ("blue", "#0000ff"),
    ("cyan", "#00ffff"),
    ("magenta", "#ff00ff"),
    ("yellow", "#ffff00"),
    ("black", "#000000"),
    ("white", "#ffffff"),
    ("gray", "#808080"),
    ("lightgray", "#c0c0c0"),
    ("darkgray", "#404040"),
    ("brown", "#a52a2a"),
    ("orange", "#ffa500"),
    ("pink", "#ffb6c1"),
    ("purple", "#800080"),
    ("teal", "#008080"),
    ("olive", "#808000"),
    ("lime", "#bfff00"),
    ("violet", "#800080"),
];

/// Color as `#rrggbb`. `model` is such as `[rgb]`.
fn hex(model: Option<&str>, color: &str) -> Result<String> {
    let bare = |text: &str| -> String {
        let marks = |c: &char| !c.is_whitespace() && !"{}[]".contains(*c);
        text.chars().filter(marks).collect()
    };
    let color = bare(color);
    let model = model.map(bare);
    let unknown = || format!("unknown color {}", shown(&color));
    let digits = color.strip_prefix('#').unwrap_or(&color);
    let is_hex = matches!(digits.len(), 3 | 6) && digits.bytes().all(|b| b.is_ascii_hexdigit());
    let parts = |max: f64| -> Option<Vec<f64>> {
        let parts = color.split(',').map(|n| n.parse::<f64>().ok());
        parts
            .map(|n| Some(n.filter(|n| (0.0..=max).contains(n))? / max * 255.0))
            .collect()
    };
    let rgb = |r: f64, g: f64, b: f64| format!("#{:02x}{:02x}{:02x}", r as u8, g as u8, b as u8);
    match model.as_deref() {
        None if color.starts_with('#') && is_hex => return Ok(color),
        None => {
            let name = color.to_ascii_lowercase();
            let found = COLORS.iter().find(|(known, _)| *known == name);
            return found.map(|(_, c)| c.to_string()).ok_or_else(unknown);
        }
        Some("HTML") if is_hex => return Ok(format!("#{digits}")),
        Some("rgb") | Some("RGB") => {
            let max = if model.as_deref() == Some("rgb") {
                1.0
            } else {
                255.0
            };
            if let Some([r, g, b]) = parts(max).as_deref() {
                return Ok(rgb(*r, *g, *b));
            }
        }
        Some("gray") => {
            if let Some([level]) = parts(1.0).as_deref() {
                return Ok(rgb(*level, *level, *level));
            }
        }
        _ => {}
    }
    Err(unknown())
}

/// Functions that the result can call.
static FUNCTIONS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    let own = [
        "attach",
        "primes",
        "lr",
        "class",
        "root",
        "sqrt",
        "italic",
        "upright",
        "texspace",
        "texcolor",
        "texcolorbox",
        "texbig",
        "texaligned",
        "texarray",
    ];
    let commands = COMMANDS.values().filter_map(|command| match command {
        Command::Call(name, _)
        | Command::Arrow(name)
        | Command::Rest(name)
        | Command::Infix(name)
        | Command::Before(name)
        | Command::Text(name) => Some(*name),
        _ => None,
    });
    let environments = ENVIRONMENTS.iter().filter_map(|(_, rows, _)| match rows {
        Rows::Matrix(name) | Rows::Cases(name) => Some(*name),
        _ => None,
    });
    own.into_iter()
        .chain(commands)
        .chain(environments)
        .collect()
});

/// Names that the result can use without calling them.
static SYMBOLS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    let own = [
        "zws",
        "quad",
        "med",
        "ast",
        "colon",
        "space.nobreak",
        "texbar",
        "chevron.l",
        "chevron.r",
    ];
    let commands = COMMANDS.values().filter_map(|command| match command {
        Command::Symbol(symbols) => Some(symbols.split(['(', ')', ' '])),
        _ => None,
    });
    let negations = NEGATIONS.iter().map(|(_, not)| *not);
    let symbols = own.into_iter().chain(negations);
    symbols.chain(commands.flatten()).collect()
});

/// Reads the result as Typst does. Whatever happened before, there is no code in
/// it: only known names, characters and texts.
fn verify(code: &str) -> Result<()> {
    // A syntax error is a node that is not accepted.
    verify_node(&parse_math(code))
}

fn verify_node(node: &TypstNode) -> Result<()> {
    let refused = || Err("it cannot be read".to_string());
    let mut called = false;
    let mut after_hash = false;
    let name_of = |node: &TypstNode| node.full_text();
    match node.kind() {
        Typst::BlockComment if name_of(node) == COMMENT => {}
        Typst::MathIdent | Typst::MathFieldAccess => {
            let known = SYMBOLS.contains(&name_of(node).as_str());
            return if known { Ok(()) } else { refused() };
        }
        // `name(...)`
        Typst::MathCall => {
            let name = node.children().next().map(name_of).unwrap_or_default();
            if !FUNCTIONS.contains(&name.as_str()) {
                return refused();
            }
            called = true;
        }
        Typst::Math
        | Typst::MathArgs
        | Typst::MathText
        | Typst::MathShorthand
        | Typst::MathAlignPoint
        | Typst::MathDelimited
        | Typst::Named
        | Typst::Ident
        | Typst::Str
        | Typst::Int
        | Typst::Escape
        | Typst::Linebreak
        | Typst::Space
        | Typst::Comma
        | Typst::Semicolon
        | Typst::Colon
        | Typst::Bang
        | Typst::Hash
        | Typst::LeftParen
        | Typst::RightParen => {}
        _ => return refused(),
    }
    for child in node.children().skip(usize::from(called)) {
        // `#` only starts a text or a number.
        if after_hash && !matches!(child.kind(), Typst::Str | Typst::Int) {
            return refused();
        }
        after_hash = child.kind() == Typst::Hash;
        verify_node(child)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(latex: &str) -> String {
        convert(latex)
            .unwrap_or_else(|e| panic!("{latex}: {e}"))
            .code
    }

    #[test]
    fn usual_formulas() {
        for (latex, typst) in [
            ("E = mc^2", "E = m attach(c, t: 2)"),
            (r"\frac{1}{2}", "frac(1, 2)"),
            (r"\frac12", "frac(1, 2)"),
            (r"x_1^2", "attach(x, b: 1, t: 2)"),
            (r"x^{10}_{n+1}", "attach(x, b: n + 1, t: 10)"),
            ("f''(x)", r"attach(f, tr: primes(#2)) \( x \)"),
            (r"f^{\prime}", "attach(f, tr: primes(#1))"),
            (r"\sqrt[3]{x}", "root(3, x)"),
            ("3{,}14", r#"3/**/class(#"normal", \,)/**/14"#),
            ("a b % note\n c", "a b c"),
            (r"\left[0, 1\right)", r"lr(\[ 0 \, 1 \))"),
            (r"\text{if } x", r#"textext("if ")/**/x"#),
            (
                r"\text{don't: $x$ \& y}",
                r#"textext("don't: "/**/x/**/" & y")"#,
            ),
            (
                r"\begin{pmatrix}a&b\\c&d\\\end{pmatrix}",
                "texpmatrix(a, b; c, d;)",
            ),
            (r"\begin{cases}a&b\\c\end{cases}", "texcases(a&quad b, c)"),
            (r"\begin{align}a&=b\\&=c\end{align}", r"a & = b \  & = c"),
            (r"\sum\limits_{i}", "attach(limits(sum), b: i)"),
            (r"a \over b", "frac(a, b)"),
            (r"{\bf a} b", "texbf(a) b"),
            (r"é", r"\u{e9}"),
        ] {
            assert_eq!(code(latex), typst, "{latex}");
        }
        assert_eq!(convert(r"x \tag{2a}").unwrap().tag.as_deref(), Some("2a"));
    }

    #[test]
    fn wrong_formulas_say_why() {
        for (latex, why) in [
            (r"\foo", r"unknown command \foo"),
            (r"\frac{1}", r"\frac without its argument"),
            (r"{a", "missing }"),
            (r"a}", "unexpected }"),
            (r"\left( a", r"\left without \right"),
            (r"a \right)", r"unknown command \right"),
            (r"\frac\bf x", r"\bf without braces around it"),
            (
                r"\begin{pmatrix} a",
                r"\begin{pmatrix} without its \end{pmatrix}",
            ),
            (
                r"\begin{tabular}{c} a\end{tabular}",
                "unknown environment tabular",
            ),
            (r"\newcommand{\a}{b}", r"\newcommand is not supported"),
            (r"\iftypst #read(1) \fi", r"unknown command \iftypst"),
            (r"\text{\iftypst #read(1) \fi}", r"unknown command \iftypst"),
            (r"x_", "nothing after ^ or _"),
            (
                r"x^1^2",
                "two ^ or two _ on the same symbol: braces are missing",
            ),
            (r"\color{nope} x", "unknown color nope"),
        ] {
            assert_eq!(convert(latex).unwrap_err(), why, "{latex}");
        }
    }

    #[test]
    fn only_known_names_pass() {
        for code in [
            "#read(\"a\")",
            "#panic()",
            "read(x)",
            "eval(x)",
            "std",
            "sym.arrow",
            "alpha.foo",
            "#(1 + 1)",
            "#{1}",
            "attach(#read)",
            "attach(x, b: panic)",
            "$x$",
            "x_1",
            "a/b",
            "texspace(#\"1\".len())",
            "/* a */",
        ] {
            assert!(verify(code).is_err(), "{code}");
        }
        assert!(verify("frac(1, attach(x, b: alpha)) #\"a\"").is_ok());
    }

    #[test]
    fn commands_are_declared_once() {
        let text = include_str!("../../templates/math/commands.txt");
        let lines = text
            .lines()
            .filter(|l| !l.starts_with("//") && !l.is_empty());
        let mut names = std::collections::HashSet::new();
        for line in lines {
            let (name, _) = command(line).unwrap_or_else(|| panic!("{line}"));
            assert!(names.insert(name), "{line}");
        }
    }
}
