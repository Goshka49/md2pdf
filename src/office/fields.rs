//! `$name$` fields for the properties and controls of an office document.

/// Field for a document property, or for the label or name of a control.
pub(super) fn property(label: &str) -> Option<String> {
    let name = slug(label)?;
    let has = |parts: &[&str]| parts.iter().any(|p| name.contains(p));
    let known = match name.as_str() {
        "creator" | "auteur" => "author",
        "company" | "société" | "entreprise" => "organization",
        "titre" => "title",
        "sous-titre" => "subtitle",
        _ if has(&["confidential", "classification"]) => "confidential",
        _ if !has(&["date"]) => return Some(name),
        "publishdate" | "publish-date" | "date-de-publication" => "date",
        _ if has(&["creat", "créat"]) => "created",
        _ if has(&["revis", "révis", "modif"]) => "date",
        _ => return Some(name),
    };
    Some(known.to_string())
}

/// Fields of the standard document properties.
pub(super) const KNOWN: [&str; 8] = [
    "title",
    "subtitle",
    "subject",
    "author",
    "organization",
    "date",
    "created",
    "confidential",
];

/// Field name from the label of a placeholder: `Client name` → `client-name`.
pub(super) fn slug(label: &str) -> Option<String> {
    // `dateRevision` holds two words.
    let mut spaced = String::new();
    for c in label.chars() {
        if c.is_uppercase() && spaced.ends_with(char::is_lowercase) {
            spaced.push(' ');
        }
        spaced.push(c);
    }
    let label = spaced;
    let words: Vec<String> = label
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    let name = words.join("-");
    (!name.is_empty() && name.chars().count() <= 40).then_some(name)
}
