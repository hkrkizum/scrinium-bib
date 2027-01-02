//! Saved Word field compatibility. No Word process is required.
use proptest::{collection::vec, prelude::*};
use reference_word::{field::Citation, protocol::Options};

proptest! {
    #[test]
    fn saved_fields_preserve_order_options_and_reject_ambiguous_tags(
        words in vec("[a-z0-9_]{1,15}", 1..15),
        page in "[0-9]{0,4}",
        prefix in "[ A-Za-z]{0,15}",
        suffix in "[a-z., ]{0,12}",
        suppress_author in any::<bool>(),
        suppress_year in any::<bool>(),
        suppress_title in any::<bool>(),
    ) {
        let mut tags: Vec<_> = words
            .iter()
            .enumerate()
            .map(|(i, w)| format!("k{i}_{w}"))
            .collect();
        let options = Options {
            page,
            prefix,
            suffix,
            suppress_author,
            suppress_year,
            suppress_title,
        };
        let field = Citation::new(tags.clone(), options.clone())
            .map_err(|_| proptest::test_runner::TestCaseError::fail("new"))?;
        let code = field.code();
        prop_assert_eq!(Citation::parse(&code), Ok(field));
        tags.push(tags[0].to_ascii_uppercase());
        prop_assert!(Citation::new(tags, options).is_err());
    }
}
