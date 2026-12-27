//! The conditions of a program (`O… if`), as far as IntuiCAM's bar stop programs use them: they
//! ask which tool is in and where the slides stand, and go on from there.
//!
//! Reference: LinuxCNC documentation, "O Codes" (if, elseif, else, endif), "Parameters"
//! (`#<name>`, `#5400` the tool, `#5420` and `#5422` the place), "Expressions" and "Messages"
//! (`(ABORT, …)`). `X` counts as a radius in `#5420` in diameter mode too, as IntuiCAM observed
//! on LinuxCNC's interpreter. Loops, subroutines and parameters in moves are not run here.

use std::collections::HashMap;

/// What a program can ask about the machine.
pub(crate) struct Stands {
    pub(crate) tool: u32,
    /// The tool's tip in the program's coordinates, as a radius.
    pub(crate) x: f64,
    pub(crate) z: f64,
}

/// The lines of a program that are run.
pub(crate) struct Taken {
    /// The program, with every line that is not run left empty.
    pub(crate) text: String,
    /// What the program says when it stops itself after the last of them.
    pub(crate) abort: Option<String>,
}

/// One `if` that is open.
struct If {
    label: String,
    /// The lines around it are run.
    outside: bool,
    /// One of its branches was run already.
    done: bool,
    /// The present branch is run.
    now: bool,
}

/// The lines of `text` that a machine standing at `at` runs.
pub(crate) fn taken(text: &str, at: &Stands) -> Result<Taken, String> {
    let mut names: HashMap<String, f64> =
        [("5400", f64::from(at.tool)), ("5420", at.x), ("5422", at.z)]
            .map(|(n, v)| (n.to_string(), v))
            .into();
    let mut open: Vec<If> = Vec::new();
    let mut out = String::with_capacity(text.len());
    for (i, raw) in text.lines().enumerate() {
        let code: String = super::strip_comments(raw)
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
            .to_ascii_lowercase();
        let err = |e: String| format!("line {}: {e}", i + 1);
        let runs = open.iter().all(|o| o.now);
        if let Some(o) = code.strip_prefix('o') {
            condition(o, &mut open, &names).map_err(err)?;
        } else if !runs {
        } else if let Some(text) = abort(raw) {
            let abort = Some(filled_in(text, &names).map_err(err)?);
            return Ok(Taken { text: out, abort });
        } else if let Some(set) = code.strip_prefix('#') {
            let (name, value) = set.split_once('=').ok_or_else(|| err("no value".into()))?;
            names.insert(name.into(), value_of(value, &names).map_err(err)?);
        } else {
            out.push_str(raw);
            if ends(&code) {
                return Ok(Taken {
                    text: out,
                    abort: None,
                });
            }
        }
        out.push('\n');
    }
    match open.pop() {
        Some(o) => Err(format!("O{} has no endif", o.label)),
        None => Ok(Taken {
            text: out,
            abort: None,
        }),
    }
}

/// Whether a block has `M2` or `M30`: what follows is not looked at.
fn ends(code: &str) -> bool {
    code.split('m').skip(1).any(|t| {
        let end = t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len());
        matches!(t[..end].parse(), Ok(2 | 30))
    })
}

/// Takes one line `O<label> word [value]`, given without its `o`.
fn condition(line: &str, open: &mut Vec<If>, names: &Names) -> Result<(), String> {
    let end = match line.starts_with('<') {
        true => line.find('>').map_or(line.len(), |i| i + 1),
        false => line
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(line.len()),
    };
    let (label, word) = line.split_at(end);
    if let Some(test) = word.strip_prefix("if") {
        let outside = open.iter().all(|o| o.now);
        let now = outside && value_of(test, names)? != 0.0;
        open.push(If {
            label: label.into(),
            outside,
            done: now,
            now,
        });
        return Ok(());
    }
    let last = open.last_mut().filter(|o| o.label == label);
    let last = last.ok_or_else(|| format!("O{label} {word} is not run by the stand-in"))?;
    if let Some(test) = word.strip_prefix("elseif") {
        last.now = last.outside && !last.done && value_of(test, names)? != 0.0;
        last.done |= last.now;
    } else if word == "else" {
        last.now = last.outside && !last.done;
        last.done = true;
    } else if word == "endif" {
        open.pop();
    } else {
        return Err(format!("O{label} {word} is not run by the stand-in"));
    }
    Ok(())
}

type Names = HashMap<String, f64>;

/// The text of `(ABORT, …)`.
fn abort(raw: &str) -> Option<&str> {
    let inside = raw.trim().strip_prefix('(')?.strip_suffix(')')?;
    let (word, text) = inside.split_once(',')?;
    word.trim()
        .eq_ignore_ascii_case("abort")
        .then_some(text.trim())
}

/// A message with its parameters' values, `%.2f` before one setting its decimals.
fn filled_in(text: &str, names: &Names) -> Result<String, String> {
    let (mut out, mut decimals, mut rest) = (String::new(), 4, text);
    while let Some(i) = rest.find(['%', '#']) {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        if let Some(format) = rest.strip_prefix("%.") {
            let (n, after) = format.split_once('f').ok_or("a format is not known")?;
            decimals = n.parse().map_err(|_| "a format is not known")?;
            rest = after;
        } else if rest.starts_with("#<") {
            let end = rest.find('>').ok_or("a name has no end")? + 1;
            let name = rest[1..end].to_ascii_lowercase();
            let v = names
                .get(&name)
                .ok_or_else(|| format!("{name} is not set"))?;
            out.push_str(&format!("{v:.decimals$}"));
            rest = &rest[end..];
        } else {
            return Err("a value in a message is not known".into());
        }
    }
    Ok(out + rest)
}

/// The value of an expression that takes all of `text`.
fn value_of(text: &str, names: &Names) -> Result<f64, String> {
    let mut rest = text;
    let v = operations(&mut rest, 0, names)?;
    if rest.is_empty() {
        Ok(v)
    } else {
        Err(format!("{rest} is not understood"))
    }
}

/// The operators, how strongly they bind, and what they do. True is 1 and false is 0.
type Operator = (&'static str, u8, fn(f64, f64) -> f64);
const OPERATORS: [Operator; 12] = [
    ("and", 0, |a, b| f64::from(a != 0.0 && b != 0.0)),
    ("or", 0, |a, b| f64::from(a != 0.0 || b != 0.0)),
    ("eq", 1, |a, b| f64::from((a - b).abs() < 1e-6)),
    ("ne", 1, |a, b| f64::from((a - b).abs() >= 1e-6)),
    ("gt", 1, |a, b| f64::from(a > b)),
    ("ge", 1, |a, b| f64::from(a >= b)),
    ("lt", 1, |a, b| f64::from(a < b)),
    ("le", 1, |a, b| f64::from(a <= b)),
    ("+", 2, |a, b| a + b),
    ("-", 2, |a, b| a - b),
    ("*", 3, |a, b| a * b),
    ("/", 3, |a, b| a / b),
];

/// Operations that bind at least as strongly as `least`.
fn operations(rest: &mut &str, least: u8, names: &Names) -> Result<f64, String> {
    let mut v = single(rest, names)?;
    let next = |rest: &str| {
        let found = OPERATORS.iter().find(|(word, ..)| rest.starts_with(word));
        found.filter(|(_, binds, _)| *binds >= least).copied()
    };
    while let Some((word, binds, does)) = next(rest) {
        *rest = &rest[word.len()..];
        v = does(v, operations(rest, binds + 1, names)?);
    }
    Ok(v)
}

/// A number, a parameter, `ABS[…]` or an expression in brackets.
fn single(rest: &mut &str, names: &Names) -> Result<f64, String> {
    let text = *rest;
    if let Some(t) = text.strip_prefix("abs") {
        *rest = t;
        return Ok(single(rest, names)?.abs());
    }
    if let Some(t) = text.strip_prefix('[') {
        *rest = t;
        let v = operations(rest, 0, names)?;
        *rest = rest.strip_prefix(']').ok_or("a bracket is not closed")?;
        return Ok(v);
    }
    let number = |t: &str| {
        t.char_indices()
            .find(|&(i, c)| !(c.is_ascii_digit() || c == '.' || i == 0 && matches!(c, '-' | '+')))
            .map_or(t.len(), |(i, _)| i)
    };
    if let Some(t) = text.strip_prefix('#') {
        let end = match t.starts_with('<') {
            true => t.find('>').ok_or("a name has no end")? + 1,
            false => number(t),
        };
        *rest = &t[end..];
        let name = &t[..end];
        return names
            .get(name)
            .copied()
            .ok_or_else(|| format!("#{name} is not set"));
    }
    let end = number(text);
    *rest = &text[end..];
    text[..end]
        .parse()
        .map_err(|_| format!("{text} is not understood"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: Stands = Stands {
        tool: 9,
        x: 0.0,
        z: 1.5,
    };

    fn run(text: &str) -> Taken {
        taken(text, &AT).unwrap_or_else(|e| panic!("{text}: {e}"))
    }

    // Reference: LinuxCNC documentation, "Expressions": the order of the operators, 1 for true,
    // and `ABS`; the values are closed form.
    #[test]
    fn expressions_have_their_values() {
        let names = Names::from([("5422".into(), 1.5), ("<pushed>".into(), -0.5)]);
        for (text, v) in [
            ("[2+3*4-1]", 13.0),
            ("[[2+3]*4]", 20.0),
            ("[8-2-1]", 5.0),
            ("[#5422-[-1.]]", 2.5),
            ("abs[#<pushed>]", 0.5),
            ("[[abs[#<pushed>]lt1]and[#5422gt2]]", 0.0),
            ("[#5422ge1.5]", 1.0),
        ] {
            assert_eq!(value_of(text, &names), Ok(v), "{text}");
        }
        for text in ["[1", "[#<no>]", "[1]2", "sin[1]"] {
            assert!(value_of(text, &names).is_err(), "{text}");
        }
    }

    // Reference: LinuxCNC documentation, "O Codes" and "Messages".
    #[test]
    fn only_the_branch_that_holds_is_run() {
        let kept = |text: &str| {
            let lines = run(text).text;
            lines.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        let branches = |n: u32| {
            format!(
                "O1 if [#5400 EQ {n}]\nX1\nO1 elseif [#5400 EQ 9]\nX2\nO1 else\nX3\nO1 endif\nX4"
            )
        };
        assert_eq!(kept(&branches(9)), "X1 X4");
        assert_eq!(kept(&branches(8)), "X2 X4");
        let inner =
            "O<a> if [0]\nO2 if [1]\nX1\n(ABORT, no)\nO2 else\nX2\nO2 endif\nO<a> endif\nX3";
        assert_eq!(kept(inner), "X3");
        assert_eq!(run(inner).text.lines().count(), 9);
        let t = run("#<by> = [#5422 - 2]\nX1\n(ABORT, OFF BY %.2f#<by> MM)\nX2");
        assert_eq!(t.abort.as_deref(), Some("OFF BY -0.50 MM"));
        assert_eq!(t.text.trim(), "X1");
        // nothing after the end counts, set or not
        assert_eq!(kept("O1 if [1]\nX1\nM02\nO1 endif\n#<a> = #<b>"), "X1 M02");
        for text in ["O1 while [1]", "O1 if [1]", "O1 endif", "#1 2"] {
            assert!(taken(text, &AT).is_err(), "{text}");
        }
    }
}
