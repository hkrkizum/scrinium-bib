//! Exclude test-only syntax without evaluating arbitrary platform conditions.
use crate::error::Result;
use proc_macro2::Span;
use std::collections::BTreeSet;
use syn::{
    Attribute, Expr, Lit, Meta, Token,
    punctuated::Punctuated,
    spanned::Spanned,
    visit::{self, Visit},
};

// A single necessary test predicate suffices for all(), whereas every
// alternative must be test-only for any(). Unknown conditions stay visible.
fn needs_tests(meta: &Meta) -> bool {
    match meta {
        Meta::Path(path) => path.is_ident("test"),
        Meta::NameValue(pair) if pair.path.is_ident("feature") => {
            matches!(&pair.value, Expr::Lit(expr) if matches!(&expr.lit, Lit::Str(name) if name.value() == "test-support"))
        }
        Meta::List(list) => {
            let Ok(args) = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
            else {
                return false;
            };
            (list.path.is_ident("all") && args.iter().any(needs_tests))
                || (list.path.is_ident("any") && !args.is_empty() && args.iter().all(needs_tests))
        }
        _ => false,
    }
}

fn test_only(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|a| {
        a.path().is_ident("test")
            || (a.path().is_ident("cfg") && a.parse_args::<Meta>().is_ok_and(|m| needs_tests(&m)))
    })
}

struct Exclusions<'a> {
    source: Vec<&'a str>,
    lines: BTreeSet<usize>,
}

impl Exclusions<'_> {
    fn exclude(&mut self, span: Span) {
        let start = span.start();
        let end = span.end();
        for line in start.line..=end.line {
            // Keep a physical line shared with a production item.
            let Some(text) = self.source.get(line.saturating_sub(1)) else {
                continue;
            };
            if line == start.line && text.chars().take(start.column).any(|c| !c.is_whitespace()) {
                continue;
            }
            if line == end.line {
                let rest = text.chars().skip(end.column).collect::<String>();
                let tail = rest.trim().trim_start_matches([';', ',']).trim_start();
                if !tail.is_empty() && !tail.starts_with("//") {
                    continue;
                }
            }
            self.lines.insert(line);
        }
    }
}

// Each node owns its attributes. Skip the entire subtree once excluded.
macro_rules! inspect {
    ($($method:ident: $node:ident),+ $(,)?) => {$(
        fn $method(&mut self, node: &'ast syn::$node) {
            if test_only(&node.attrs) {
                self.exclude(node.span());
            } else {
                visit::$method(self, node);
            }
        }
    )+};
}

impl<'ast> Visit<'ast> for Exclusions<'_> {
    inspect! {
        visit_item_mod: ItemMod, visit_item_fn: ItemFn, visit_item_impl: ItemImpl,
        visit_item_trait: ItemTrait, visit_item_const: ItemConst, visit_item_static: ItemStatic,
        visit_item_struct: ItemStruct, visit_item_enum: ItemEnum, visit_variant: Variant,
        visit_trait_item_fn: TraitItemFn, visit_impl_item_fn: ImplItemFn,
        visit_impl_item_const: ImplItemConst, visit_field: Field, visit_field_value: FieldValue,
        visit_local: Local, visit_arm: Arm, visit_stmt_macro: StmtMacro,
        visit_expr_call: ExprCall, visit_expr_method_call: ExprMethodCall, visit_expr_try: ExprTry,
        visit_expr_assign: ExprAssign, visit_expr_if: ExprIf, visit_expr_block: ExprBlock,
        visit_expr_match: ExprMatch, visit_expr_return: ExprReturn,
    }

    fn visit_item_macro(&mut self, node: &'ast syn::ItemMacro) {
        if test_only(&node.attrs)
            || node
                .mac
                .path
                .segments
                .last()
                .is_some_and(|s| s.ident == "proptest")
        {
            self.exclude(node.span());
        }
    }
}

pub(super) fn test_lines(source: &str) -> Result<BTreeSet<usize>> {
    let file = syn::parse_file(source)?;
    let mut visitor = Exclusions {
        source: source.lines().collect(),
        lines: BTreeSet::new(),
    };
    if test_only(&file.attrs) {
        visitor.lines.extend(1..=visitor.source.len());
    } else {
        visitor.visit_file(&file);
    }
    Ok(visitor.lines)
}
