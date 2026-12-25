//! `tr!`, used through `intuigui-words`.
//!
//! The German texts are read from a gettext PO file (GNU gettext manual, "The Format of PO
//! Files") while compiling, so a text without German does not build, the program carries no
//! table to search, and `format!` checks the placeholders of both languages.

use std::collections::HashMap;
use std::sync::OnceLock;

use proc_macro::{Delimiter, Group, Literal, Span, TokenStream, TokenTree};

mod po;

/// The German texts by the English ones.
fn german() -> &'static HashMap<String, String> {
    static TABLE: OnceLock<HashMap<String, String>> = OnceLock::new();
    TABLE.get_or_init(|| {
        po::entries(include_str!("../../intuigui-words/po/de.po"))
            .into_iter()
            .collect()
    })
}

/// A text in the language on the screen: `tr!("No name")` is a `&'static str`, and
/// `tr!("Tool {n}")` or `tr!("Line {}", n)` a `String` with `format!`'s placeholders.
/// The German text stands in `crates/intuigui-words/po/de.po`; where its words come in
/// another order, it numbers the placeholders (`{1} … {0}`).
#[proc_macro]
pub fn tr(input: TokenStream) -> TokenStream {
    expand(input).unwrap_or_else(|(span, why)| error(span, &why))
}

fn expand(input: TokenStream) -> Result<TokenStream, (Span, String)> {
    let all: Vec<TokenTree> = input.into_iter().collect();
    let Some(first) = all.first() else {
        return Err((Span::call_site(), "tr! needs a text".into()));
    };
    let english = po::rust_text(&literal(first).to_string())
        .ok_or_else(|| (first.span(), "tr! needs a text in quotes".to_string()))?;
    let german = german().get(&english).ok_or_else(|| {
        (
            first.span(),
            format!("no German for {english:?} in crates/intuigui-words/po/de.po"),
        )
    })?;
    let mut translated = Literal::string(german);
    // The span finds the variables of `{name}` where the macro was called.
    translated.set_span(first.span());
    let mut second = all.clone();
    second[0] = translated.into();

    let formats = all.len() > 1 || po::has_placeholder(&english);
    let arm = |tokens: Vec<TokenTree>| -> TokenStream {
        let text: TokenStream = tokens.into_iter().collect();
        if !formats {
            return text;
        }
        let mut call = code("::std::format!");
        call.extend([TokenTree::from(Group::new(Delimiter::Parenthesis, text))]);
        call
    };
    let block = |t: TokenStream| TokenTree::from(Group::new(Delimiter::Brace, t));
    let mut choice = code("if ::intuigui_words::is_german()");
    choice.extend([block(arm(second))]);
    choice.extend(code("else"));
    choice.extend([block(arm(all))]);
    Ok(block(choice).into())
}

/// The literal itself: one passed on by a `macro_rules!` macro comes in an invisible group.
fn literal(t: &TokenTree) -> TokenTree {
    match t {
        TokenTree::Group(g) if g.delimiter() == Delimiter::None => g
            .stream()
            .into_iter()
            .next()
            .map_or(t.clone(), |t| literal(&t)),
        t => t.clone(),
    }
}

fn code(rust: &str) -> TokenStream {
    rust.parse().unwrap_or_default()
}

fn error(span: Span, why: &str) -> TokenStream {
    let mut text = Literal::string(why);
    text.set_span(span);
    let mut call = code("::std::compile_error!");
    call.extend([TokenTree::from(Group::new(
        Delimiter::Parenthesis,
        TokenTree::from(text).into(),
    ))]);
    TokenTree::from(Group::new(Delimiter::Brace, call)).into()
}
