//! Technology library placeholder (M0).
//!
//! M0 defines only a placeholder library type. No cell models or mapping
//! tables are implemented yet.

/// Placeholder technology library.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TechLibrary {
    /// Library name.
    pub name: String,
}

impl TechLibrary {
    /// Create an empty placeholder library with the given name.
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholder_library_keeps_name() {
        let lib = TechLibrary::new("m0");
        assert_eq!(lib.name, "m0");
    }
}
