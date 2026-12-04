//! Type kinds and member sections, mirroring rustdoc's struct/enum/trait/fn split.
//!
//! Unity pages label types `class`, `struct`, `interface` or `enumeration`; the
//! toc groups them as Classes/Structs/Interfaces/Enumerations/Attributes.

/// What a documented type is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TypeKind {
    Class,
    Struct,
    Interface,
    Enum,
}

impl TypeKind {
    /// Map a toc group title to a kind.
    pub fn from_group(group: &str) -> Option<TypeKind> {
        match group {
            "Classes" | "Attributes" => Some(TypeKind::Class),
            "Structs" => Some(TypeKind::Struct),
            "Interfaces" => Some(TypeKind::Interface),
            "Enumerations" => Some(TypeKind::Enum),
            _ => None,
        }
    }

    pub const ALL: [TypeKind; 4] =
        [TypeKind::Struct, TypeKind::Class, TypeKind::Interface, TypeKind::Enum];

    /// File-name prefix, e.g. `class.Transform.html`.
    pub fn slug(self) -> &'static str {
        match self {
            TypeKind::Class => "class",
            TypeKind::Struct => "struct",
            TypeKind::Interface => "interface",
            TypeKind::Enum => "enum",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            TypeKind::Class => "Class",
            TypeKind::Struct => "Struct",
            TypeKind::Interface => "Interface",
            TypeKind::Enum => "Enum",
        }
    }

    pub fn plural(self) -> &'static str {
        match self {
            TypeKind::Class => "Classes",
            TypeKind::Struct => "Structs",
            TypeKind::Interface => "Interfaces",
            TypeKind::Enum => "Enums",
        }
    }

    /// Section id on namespace pages.
    pub fn section_id(self) -> &'static str {
        match self {
            TypeKind::Class => "classes",
            TypeKind::Struct => "structs",
            TypeKind::Interface => "interfaces",
            TypeKind::Enum => "enums",
        }
    }

    /// rustdoc CSS class that gives the right link color.
    pub fn rustdoc_class(self) -> &'static str {
        match self {
            TypeKind::Class | TypeKind::Struct => "struct",
            TypeKind::Interface => "trait",
            TypeKind::Enum => "enum",
        }
    }

    /// Search kind code. Keep in sync with `KINDS` in `static/unitydoc-search.js`.
    pub fn search_code(self) -> u8 {
        match self {
            TypeKind::Class => 1,
            TypeKind::Struct => 2,
            TypeKind::Interface => 3,
            TypeKind::Enum => 4,
        }
    }
}

/// A member group on a type page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    Variants,
    Constructors,
    Properties,
    StaticProperties,
    Methods,
    ProtectedMethods,
    StaticMethods,
    Messages,
    Events,
    Operators,
    Delegates,
}

impl Section {
    /// Stable display order.
    pub const ALL: [Section; 11] = [
        Section::Variants,
        Section::Constructors,
        Section::Properties,
        Section::StaticProperties,
        Section::Methods,
        Section::ProtectedMethods,
        Section::StaticMethods,
        Section::Messages,
        Section::Events,
        Section::Operators,
        Section::Delegates,
    ];

    /// Map an `h3` title from a type page. Enums list their values under
    /// "Properties", which become variants.
    pub fn from_title(title: &str, is_enum: bool) -> Option<Section> {
        Some(match title {
            "Properties" if is_enum => Section::Variants,
            "Properties" => Section::Properties,
            "Static Properties" => Section::StaticProperties,
            "Constructors" => Section::Constructors,
            "Public Methods" => Section::Methods,
            "Protected Methods" => Section::ProtectedMethods,
            "Static Methods" => Section::StaticMethods,
            "Messages" => Section::Messages,
            "Events" => Section::Events,
            "Operators" => Section::Operators,
            "Delegates" => Section::Delegates,
            _ => return None,
        })
    }

    pub fn title(self) -> &'static str {
        match self {
            Section::Variants => "Variants",
            Section::Constructors => "Constructors",
            Section::Properties => "Properties",
            Section::StaticProperties => "Static Properties",
            Section::Methods => "Public Methods",
            Section::ProtectedMethods => "Protected Methods",
            Section::StaticMethods => "Static Methods",
            Section::Messages => "Messages",
            Section::Events => "Events",
            Section::Operators => "Operators",
            Section::Delegates => "Delegates",
        }
    }

    /// Section heading id.
    pub fn id(self) -> &'static str {
        match self {
            Section::Variants => "variants",
            Section::Constructors => "constructors",
            Section::Properties => "properties",
            Section::StaticProperties => "static-properties",
            Section::Methods => "methods",
            Section::ProtectedMethods => "protected-methods",
            Section::StaticMethods => "static-methods",
            Section::Messages => "messages",
            Section::Events => "events",
            Section::Operators => "operators",
            Section::Delegates => "delegates",
        }
    }

    /// Member anchor prefix, e.g. `method.Translate`.
    pub fn prefix(self) -> &'static str {
        match self {
            Section::Variants => "variant",
            Section::Constructors => "ctor",
            Section::Properties | Section::StaticProperties => "prop",
            Section::Methods | Section::ProtectedMethods | Section::StaticMethods => "method",
            Section::Messages => "message",
            Section::Events => "event",
            Section::Operators => "op",
            Section::Delegates => "delegate",
        }
    }

    /// rustdoc section class for the member `<section>`.
    pub fn css_class(self) -> &'static str {
        match self {
            Section::Variants => "variant",
            Section::Properties | Section::StaticProperties => "structfield",
            _ => "method",
        }
    }

    /// Search kind code. Keep in sync with `KINDS` in `static/unitydoc-search.js`.
    pub fn search_code(self) -> u8 {
        match self {
            Section::Constructors => 5,
            Section::Methods | Section::ProtectedMethods | Section::StaticMethods => 6,
            Section::Properties | Section::StaticProperties => 7,
            Section::Messages => 8,
            Section::Events => 9,
            Section::Operators => 10,
            Section::Variants => 11,
            Section::Delegates => 12,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enum_properties_become_variants() {
        assert_eq!(Section::from_title("Properties", true), Some(Section::Variants));
        assert_eq!(Section::from_title("Properties", false), Some(Section::Properties));
        assert_eq!(Section::from_title("Description", false), None);
    }

    #[test]
    fn search_codes_are_unique() {
        let mut codes: Vec<u8> = Section::ALL.iter().map(|s| s.search_code()).collect();
        codes.sort_unstable();
        codes.dedup();
        // Methods share one code across three sections, properties across two.
        assert_eq!(codes.len(), 8);
    }
}
