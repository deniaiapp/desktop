//! The arithmetic language of calculator blocks (`lib/intelligent-ui/expression.ts`):
//! numbers, the calculator's inputs, a fixed set of functions and operators.

use std::collections::{BTreeSet, HashMap};

const MAX_LENGTH: usize = 500;
const MAX_DEPTH: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    And,
    Or,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Function {
    Abs,
    Ceil,
    Clamp,
    Exp,
    Floor,
    Log,
    Log10,
    Max,
    Min,
    Pow,
    Round,
    Sqrt,
}

#[derive(Debug)]
enum Node {
    Number(f64),
    Variable(String),
    Negate(Box<Node>),
    Not(Box<Node>),
    Binary(Op, Box<Node>, Box<Node>),
    Conditional(Box<[Node; 3]>),
    Call(Function, Vec<Node>),
}

/// A formula that parsed.
#[derive(Debug)]
pub struct Expression(Node);

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Number(f64),
    Name(String),
    Symbol(&'static str),
}

const SYMBOLS: [&str; 21] = [
    "**", "<=", ">=", "==", "!=", "&&", "||", "+", "-", "*", "/", "%", "^", "<", ">", "!", "?",
    ":", "(", ")", ",",
];

fn tokenize(source: &str) -> Option<Vec<Token>> {
    let mut tokens = Vec::new();
    let mut rest = source.trim_start();
    while let Some(first) = rest.chars().next() {
        let length = number_length(rest);
        if length > 0 {
            tokens.push(Token::Number(rest[..length].parse().ok()?));
            rest = &rest[length..];
        } else if first.is_ascii_alphabetic() || first == '_' {
            let end = rest
                .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .unwrap_or(rest.len());
            tokens.push(Token::Name(rest[..end].into()));
            rest = &rest[end..];
        } else {
            let symbol = SYMBOLS
                .into_iter()
                .find(|symbol| rest.starts_with(symbol))?;
            rest = &rest[symbol.len()..];
            // `**` is another way to write `^`.
            tokens.push(Token::Symbol(if symbol == "**" { "^" } else { symbol }));
        }
        rest = rest.trim_start();
    }
    Some(tokens)
}

/// Length of the number `text` starts with: `12`, `1.5`, `.5`, `1e3`.
fn number_length(text: &str) -> usize {
    let bytes = text.as_bytes();
    let digits = |from: usize| {
        bytes[from..]
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count()
    };
    let whole = digits(0);
    let mut end = whole;
    if bytes.get(end) == Some(&b'.') {
        let fraction = digits(end + 1);
        if whole == 0 && fraction == 0 {
            return 0;
        }
        end += 1 + fraction;
    }
    if end > 0 && matches!(bytes.get(end), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
        if end + 1 + sign < bytes.len() {
            let exponent = digits(end + 1 + sign);
            if exponent > 0 {
                end += 1 + sign + exponent;
            }
        }
    }
    end
}

struct Parser {
    tokens: std::iter::Peekable<std::vec::IntoIter<Token>>,
    depth: usize,
}

/// Operators by how loosely they bind, loosest first.
const LEVELS: [&[(&str, Op)]; 6] = [
    &[("||", Op::Or)],
    &[("&&", Op::And)],
    &[("==", Op::Eq), ("!=", Op::Ne)],
    &[("<", Op::Lt), ("<=", Op::Le), (">", Op::Gt), (">=", Op::Ge)],
    &[("+", Op::Add), ("-", Op::Sub)],
    &[("*", Op::Mul), ("/", Op::Div), ("%", Op::Rem)],
];

impl Parser {
    fn eat(&mut self, symbol: &str) -> bool {
        self.tokens
            .next_if(|token| matches!(token, Token::Symbol(found) if *found == symbol))
            .is_some()
    }

    fn enter(&mut self) -> Option<()> {
        self.depth += 1;
        (self.depth <= MAX_DEPTH).then_some(())
    }

    fn conditional(&mut self) -> Option<Node> {
        self.enter()?;
        let test = self.binary(0)?;
        let node = if self.eat("?") {
            let yes = self.conditional()?;
            if !self.eat(":") {
                return None;
            }
            Node::Conditional(Box::new([test, yes, self.conditional()?]))
        } else {
            test
        };
        self.depth -= 1;
        Some(node)
    }

    fn binary(&mut self, level: usize) -> Option<Node> {
        let Some(operators) = LEVELS.get(level) else {
            return self.unary();
        };
        let mut left = self.binary(level + 1)?;
        while let Some(&(_, op)) = operators
            .iter()
            .find(|(symbol, _)| self.tokens.peek() == Some(&Token::Symbol(symbol)))
        {
            self.tokens.next();
            let right = self.binary(level + 1)?;
            left = Node::Binary(op, Box::new(left), Box::new(right));
        }
        Some(left)
    }

    fn unary(&mut self) -> Option<Node> {
        let sign = ["-", "+", "!"].into_iter().find(|sign| self.eat(sign));
        let Some(sign) = sign else {
            return self.power();
        };
        self.enter()?;
        let operand = self.unary()?;
        self.depth -= 1;
        Some(match sign {
            "-" => Node::Negate(Box::new(operand)),
            "!" => Node::Not(Box::new(operand)),
            _ => operand,
        })
    }

    fn power(&mut self) -> Option<Node> {
        let base = self.primary()?;
        if !self.eat("^") {
            return Some(base);
        }
        self.enter()?;
        // Right-associative, and tighter than a minus on its left.
        let exponent = self.unary()?;
        self.depth -= 1;
        Some(Node::Binary(Op::Pow, Box::new(base), Box::new(exponent)))
    }

    fn primary(&mut self) -> Option<Node> {
        match self.tokens.next()? {
            Token::Number(value) => Some(Node::Number(value)),
            Token::Name(name) if self.eat("(") => {
                let (function, arity) = function(&name)?;
                let mut arguments = Vec::new();
                if !self.eat(")") {
                    arguments.push(self.conditional()?);
                    while self.eat(",") {
                        arguments.push(self.conditional()?);
                    }
                    if !self.eat(")") {
                        return None;
                    }
                }
                arity
                    .contains(&arguments.len())
                    .then_some(Node::Call(function, arguments))
            }
            Token::Name(name) if name == "pi" => Some(Node::Number(std::f64::consts::PI)),
            Token::Name(name) => Some(Node::Variable(name)),
            Token::Symbol("(") => {
                let node = self.conditional()?;
                self.eat(")").then_some(node)
            }
            Token::Symbol(_) => None,
        }
    }
}

fn function(name: &str) -> Option<(Function, std::ops::RangeInclusive<usize>)> {
    Some(match name {
        "abs" => (Function::Abs, 1..=1),
        "ceil" => (Function::Ceil, 1..=1),
        "clamp" => (Function::Clamp, 3..=3),
        "exp" => (Function::Exp, 1..=1),
        "floor" => (Function::Floor, 1..=1),
        "log" => (Function::Log, 1..=1),
        "log10" => (Function::Log10, 1..=1),
        "max" => (Function::Max, 1..=16),
        "min" => (Function::Min, 1..=16),
        "pow" => (Function::Pow, 2..=2),
        "round" => (Function::Round, 1..=2),
        "sqrt" => (Function::Sqrt, 1..=1),
        _ => return None,
    })
}

impl Expression {
    /// `None` when `source` is not a formula.
    pub fn parse(source: &str) -> Option<Self> {
        if source.len() > MAX_LENGTH {
            return None;
        }
        let mut parser = Parser {
            tokens: tokenize(source)?.into_iter().peekable(),
            depth: 0,
        };
        let node = parser.conditional()?;
        parser.tokens.next().is_none().then_some(Self(node))
    }

    /// The names it reads.
    pub fn variables(&self) -> BTreeSet<&str> {
        let mut names = BTreeSet::new();
        self.0.collect(&mut names);
        names
    }

    /// Its value; bad math and unknown names give a non-finite number.
    pub fn evaluate(&self, variables: &HashMap<&str, f64>) -> f64 {
        self.0.evaluate(variables)
    }
}

fn truthy(value: f64) -> bool {
    value != 0. && !value.is_nan()
}

/// `x ** y` of JavaScript, where a NaN on either side of a nonzero power stays.
fn power(x: f64, y: f64) -> f64 {
    if y.is_nan() || (x.abs() == 1. && y.is_infinite()) {
        f64::NAN
    } else {
        x.powf(y)
    }
}

/// `Math.round`: halves go up.
fn round(value: f64) -> f64 {
    (value + 0.5).floor()
}

/// The largest or smallest value; any NaN wins.
fn extreme(values: &[f64], pick: fn(f64, f64) -> f64, start: f64) -> f64 {
    values.iter().fold(start, |best, &value| {
        if best.is_nan() || value.is_nan() {
            f64::NAN
        } else {
            pick(best, value)
        }
    })
}

impl Node {
    fn collect<'a>(&'a self, names: &mut BTreeSet<&'a str>) {
        match self {
            Self::Number(_) => {}
            Self::Variable(name) => {
                names.insert(name);
            }
            Self::Negate(node) | Self::Not(node) => node.collect(names),
            Self::Binary(_, left, right) => {
                left.collect(names);
                right.collect(names);
            }
            Self::Conditional(nodes) => nodes.iter().for_each(|node| node.collect(names)),
            Self::Call(_, nodes) => nodes.iter().for_each(|node| node.collect(names)),
        }
    }

    fn evaluate(&self, variables: &HashMap<&str, f64>) -> f64 {
        let flag = |value: bool| f64::from(u8::from(value));
        match self {
            Self::Number(value) => *value,
            Self::Variable(name) => variables.get(name.as_str()).copied().unwrap_or(f64::NAN),
            Self::Negate(node) => -node.evaluate(variables),
            Self::Not(node) => flag(!truthy(node.evaluate(variables))),
            Self::Conditional(nodes) => {
                let [test, yes, no] = nodes.as_ref();
                if truthy(test.evaluate(variables)) {
                    yes.evaluate(variables)
                } else {
                    no.evaluate(variables)
                }
            }
            Self::Binary(op, left, right) => {
                let (left, right) = (left.evaluate(variables), right.evaluate(variables));
                match op {
                    Op::Add => left + right,
                    Op::Sub => left - right,
                    Op::Mul => left * right,
                    Op::Div => left / right,
                    Op::Rem => left % right,
                    Op::Pow => power(left, right),
                    Op::Lt => flag(left < right),
                    Op::Le => flag(left <= right),
                    Op::Gt => flag(left > right),
                    Op::Ge => flag(left >= right),
                    Op::Eq => flag(left == right),
                    Op::Ne => flag(left != right),
                    Op::And => flag(truthy(left) && truthy(right)),
                    Op::Or => flag(truthy(left) || truthy(right)),
                }
            }
            Self::Call(function, nodes) => {
                let values: Vec<f64> = nodes.iter().map(|node| node.evaluate(variables)).collect();
                let max = |values: &[f64]| extreme(values, f64::max, f64::NEG_INFINITY);
                let min = |values: &[f64]| extreme(values, f64::min, f64::INFINITY);
                let x = values[0];
                match function {
                    Function::Abs => x.abs(),
                    Function::Ceil => x.ceil(),
                    Function::Clamp => min(&[max(&[x, values[1]]), values[2]]),
                    Function::Exp => x.exp(),
                    Function::Floor => x.floor(),
                    Function::Log => x.ln(),
                    Function::Log10 => x.log10(),
                    Function::Max => max(&values),
                    Function::Min => min(&values),
                    Function::Pow => power(x, values[1]),
                    Function::Round => {
                        let digits = values.get(1).copied().unwrap_or(0.);
                        let factor = if digits.is_nan() {
                            f64::NAN
                        } else {
                            10f64.powi(digits.trunc().clamp(0., 10.) as i32)
                        };
                        round(x * factor) / factor
                    }
                    Function::Sqrt => x.sqrt(),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::Expression;

    fn run(source: &str) -> Option<f64> {
        Expression::parse(source).map(|formula| formula.evaluate(&HashMap::new()))
    }

    #[test]
    fn evaluates_formulas() {
        for (source, expected) in [
            ("1 + 2 * 3", 7.),
            ("(1 + 2) * 3", 9.),
            ("2 ^ 3 ^ 2", 512.),
            ("2 ** 3", 8.),
            ("-2 ^ 2", -4.),
            ("10 % 4", 2.),
            ("1 < 2 && 3 > 2", 1.),
            ("!0 || 0", 1.),
            ("5 > 3 ? 10 : 20", 10.),
            ("round(2.345, 2)", 2.35),
            ("max(1, 7, 3) + min(4, 2)", 9.),
            ("clamp(12, 0, 10)", 10.),
            ("round(pi, 1)", 3.1),
            ("1e3 / .5", 2000.),
        ] {
            let value = run(source).expect(source);
            assert!((value - expected).abs() < 0.005, "{source}: {value}");
        }
    }

    #[test]
    fn reads_its_inputs() {
        let formula = Expression::parse("bill * (1 + tip) / people").unwrap();
        assert!(
            formula
                .variables()
                .into_iter()
                .eq(["bill", "people", "tip"])
        );
        let values = HashMap::from([("bill", 100.), ("tip", 0.2), ("people", 4.)]);
        assert_eq!(formula.evaluate(&values), 30.);
        let circle = Expression::parse("pi * r ^ 2").unwrap();
        assert!(circle.variables().into_iter().eq(["r"]));
    }

    #[test]
    fn bad_math_is_not_finite() {
        assert_eq!(run("1 / 0"), Some(f64::INFINITY));
        for source in [
            "missing + 1",
            "max(1, missing)",
            "1 ^ missing",
            "constructor",
        ] {
            assert!(run(source).unwrap().is_nan(), "{source}");
        }
    }

    #[test]
    fn rejects_everything_else() {
        for source in [
            "", "alert(1)", "a.b", "x = 1", "1 +", "(1", "round()", "pow(1)", "`1`", "1 ; 2",
            "1 2", "あ",
        ] {
            assert!(Expression::parse(source).is_none(), "{source}");
        }
        assert!(Expression::parse(&("1+".repeat(300) + "1")).is_none());
        assert!(Expression::parse(&("(".repeat(200) + "1" + &")".repeat(200))).is_none());
    }
}
