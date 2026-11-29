//! External module declarations from the loaded rules (§2.5.4, §2.5.5).
//!
//! A section declares one compiled-in pack when it carries an `Entry=` key:
//!
//! ```ini
//! [MyShieldPack]
//! Entry=shield          ; the pack's canonical entry name
//! Name=My Shield Pack   ; optional label
//! Update.After=bomb      ; optional module update anchor
//! Update.Priority=100   ; order inside one anchor, low first
//! ```
//!
//! The section name is a label only. Reads go through the native readers, so a
//! present-but-empty `Entry=` keeps a later rules pass's earlier value, exactly
//! as `ReadString` would. Numbering is **not** decided here: §2.5.5 assigns
//! external indices by canonical entry order, and `Update.After`/`Priority`
//! only order the update chain.
//!
//! Nothing in this file knows which packs the build linked; a declaration for an
//! unknown entry is the catalog builder's refusal, not a parse error here.

use crate::rules::ini_parser::IniFile;

/// Key whose presence turns a section into a declaration.
pub const ENTRY_KEY: &str = "Entry";
/// Optional human label for the pack.
pub const NAME_KEY: &str = "Name";
/// Optional builtin update stage the pack follows.
pub const AFTER_KEY: &str = "Update.After";
/// Order inside one anchor; low runs first.
pub const PRIORITY_KEY: &str = "Update.Priority";

const ENTRY_CAPACITY: usize = 64;
const NAME_CAPACITY: usize = 64;

/// One external module a rules file declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalModuleDecl {
    /// The physical section that declared it (a label, not an identity).
    pub section: String,
    /// The pack's canonical entry name (`Entry=`).
    pub entry: String,
    /// Display label: `Name=` when present, else the entry.
    pub label: String,
    /// Stage this pack follows, when it names one: any module of this match's
    /// table, builtin stage name or external entry.
    pub after: Option<String>,
    /// Order inside one anchor; low runs first. Default 0.
    pub priority: i32,
}

/// Every declaration one rules load produced, plus the sections it refused.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExternalModuleCatalog {
    decls: Vec<ExternalModuleDecl>,
    rejected: Vec<String>,
}

impl ExternalModuleCatalog {
    /// The declarations, in section order.
    pub fn decls(&self) -> &[ExternalModuleDecl] {
        &self.decls
    }

    /// Declarations refused while reading, each naming its section and reason.
    pub fn rejected(&self) -> &[String] {
        &self.rejected
    }

    /// Whether no section declared a pack.
    pub fn is_empty(&self) -> bool {
        self.decls.is_empty()
    }

    /// One declaration wins per entry: the later one replaces it in place, so
    /// the order the entry first appeared in still decides the chain. This is
    /// the single rule for both a merged document (the game's own layer order)
    /// and [`Self::layered_over`].
    fn upsert(&mut self, decl: ExternalModuleDecl) {
        match self
            .decls
            .iter_mut()
            .find(|existing| existing.entry.eq_ignore_ascii_case(&decl.entry))
        {
            Some(existing) => *existing = decl,
            None => self.decls.push(decl),
        }
    }

    /// Read one INI layer over another (§2.5.4): a later layer that declares
    /// the same entry replaces that declaration in place, so the section order
    /// of the first layer still decides the chain; new entries append, and
    /// refusals from both layers accumulate.
    pub fn layered_over(mut self, later: Self) -> Self {
        for decl in later.decls {
            self.upsert(decl);
        }
        self.rejected.extend(later.rejected);
        self
    }
}

/// Read every section that carries `Entry=`. The rules agreement reads the
/// selected rules root through this same function, so a mod's declarations
/// enter the match the way the game reads them.
///
/// The `IniFile` handed here is usually a **merged** document: the rules root,
/// the selected mode INI and the map layer over one another, in that order.
/// A later layer that declares the same entry therefore arrives as a later
/// section, and replacing in place is what makes an override win. Reading a
/// single file is the same rule with one layer.
pub fn parse_external_modules(ini: &IniFile) -> ExternalModuleCatalog {
    let mut catalog = ExternalModuleCatalog::default();
    for name in ini.section_names() {
        let Some(section) = ini.section(name) else {
            continue;
        };
        if !section.is_present(ENTRY_KEY) {
            continue;
        }
        let Some(entry) = section.read_name(ENTRY_KEY, ENTRY_CAPACITY) else {
            catalog
                .rejected
                .push(format!("[{name}] carries {ENTRY_KEY}= but no name"));
            continue;
        };
        let label = section
            .read_name(NAME_KEY, NAME_CAPACITY)
            .unwrap_or(entry)
            .to_string();
        let after = section
            .read_name(AFTER_KEY, NAME_CAPACITY)
            .map(str::to_string);
        let priority = section.read_int(PRIORITY_KEY, 0);
        catalog.upsert(ExternalModuleDecl {
            section: name.to_string(),
            entry: entry.to_string(),
            label,
            after,
            priority,
        });
    }
    catalog
}

#[cfg(all(test, tests_rules_a_n))]
#[path = "external_module_tests.rs"]
mod tests;
