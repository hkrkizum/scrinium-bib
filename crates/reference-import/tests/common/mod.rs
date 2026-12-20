use reference_import::ImportedRecord;

pub fn values<'a>(record: &'a ImportedRecord, name: &str) -> Vec<&'a str> {
    record
        .work
        .metadata
        .iter()
        .filter(|field| field.name == name)
        .map(|field| field.value.as_str())
        .collect()
}
