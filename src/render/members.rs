//! Member entries: one collapsible entry per overload, with Unity's example or the best
//! example unitydoc can show for it.

use super::{Site, original_url};
use crate::docs::{
    Highlighter, PageContext, blocks_html, code_text, escape_html, obsolete_message,
    signature_blocks_of, signature_html, signature_text,
};
use crate::examples;
use crate::kind::Section;
use crate::model::{MemberEntry, TypeEntry};
use crate::unity_html;
use crate::views::{self, OverloadEntry};
use scraper::{ElementRef, Html, Selector};
use std::collections::HashSet;
use std::fmt::Write as _;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};

/// An example Unity wrote itself (JS examples are ignored).
static EXAMPLE_SELECTOR: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse("pre.codeExampleCS").unwrap());

/// Where an example shown under an overload came from.
#[derive(Clone, Copy)]
enum ExampleKind {
    /// Unity's own example from elsewhere in the type, shown as written.
    Official,
    /// A sibling's or the type's official example with the call arguments changed.
    Adapted,
    /// Built from the declaration alone.
    Generated,
}

/// Counts of the examples added, for the build report.
#[derive(Default)]
pub struct ExampleCounts {
    pub official: AtomicUsize,
    pub adapted: AtomicUsize,
    pub generated: AtomicUsize,
}

impl ExampleCounts {
    fn record(&self, kind: ExampleKind) {
        let counter = match kind {
            ExampleKind::Official => &self.official,
            ExampleKind::Adapted => &self.adapted,
            ExampleKind::Generated => &self.generated,
        };
        counter.fetch_add(1, Ordering::Relaxed);
    }
}

/// One example shown under an overload.
struct ShownExample {
    block_html: String,
    kind: ExampleKind,
}

/// What the overload entries of one member share.
struct MemberScope<'s, 'c> {
    type_entry: &'s TypeEntry,
    member: &'s MemberEntry,
    context: &'s PageContext<'c>,
    example_pool: &'s [examples::PoolEntry],
    infos: &'s [OverloadInfo],
}

/// What an overload shows: its first declaration and Unity's own example code, so an
/// overload without an example can borrow the logic of a sibling's.
struct OverloadInfo {
    signature: Option<String>,
    example_codes: Vec<String>,
}

/// Highlighted HTML for a piece of example code.
fn highlight(code: &str) -> String {
    let mut highlighted = String::new();
    Highlighter::default().feed(code.trim(), &mut highlighted);

    highlighted
}

/// An official example from another page of the same type, shown as written and credited to
/// the page it comes from (it is Unity's text, not generated).
fn official_block(code: &str, source_stem: &str, context: &PageContext) -> String {
    let source_link = context
        .model
        .links
        .get(source_stem)
        .map(|link| (link.class.to_string(), format!("{}{}", context.root, link.url)));

    views::official_example(highlight(code), source_stem.to_string(), source_link)
}

impl Site<'_> {
    /// Official examples from this type's own page and all its member pages: context that an
    /// overload without an example can reuse or adapt (see `examples::context_donors`).
    pub(super) fn example_pool(
        &self,
        type_entry: &TypeEntry,
        page_content: ElementRef,
    ) -> Vec<examples::PoolEntry> {
        let mut pool: Vec<examples::PoolEntry> = page_content
            .select(&EXAMPLE_SELECTOR)
            .map(code_text)
            .filter(|code| !code.is_empty())
            .map(|code| examples::PoolEntry {
                code,
                source: type_entry.stem.clone(),
            })
            .collect();

        let mut seen_stems = HashSet::new();
        for member in &type_entry.members {
            if !seen_stems.insert(member.stem.as_str()) {
                continue;
            }
            let Ok(page_bytes) =
                std::fs::read(self.source.script_reference.join(format!("{}.html", member.stem)))
            else {
                continue;
            };

            let page_html = String::from_utf8_lossy(&page_bytes);
            pool.extend(examples::extract_example_codes(&page_html).into_iter().map(|code| {
                examples::PoolEntry {
                    code,
                    source: member.stem.clone(),
                }
            }));
        }

        pool
    }

    /// One member: an entry per overload, each with its declarations, docs and example.
    pub(super) fn member_html(
        &self,
        type_entry: &TypeEntry,
        member: &MemberEntry,
        context: &PageContext,
        example_pool: &[examples::PoolEntry],
    ) -> String {
        let page_bytes =
            std::fs::read(self.source.script_reference.join(format!("{}.html", member.stem))).ok();
        let page_html = page_bytes.map(|bytes| String::from_utf8_lossy(&bytes).to_string());
        let document = page_html.as_deref().map(Html::parse_document);
        let page_content = document.as_ref().and_then(unity_html::content_root);

        let Some(page_content) = page_content else {
            self.failed_members.fetch_add(1, Ordering::Relaxed);

            return views::member_without_page(
                member.anchor.clone(),
                member.section.css_class().to_string(),
                member.name.clone(),
                member.description.clone(),
            );
        };

        let overloads = unity_html::overloads(page_content);
        let infos = Self::overload_infos(&overloads);
        let scope = MemberScope {
            type_entry,
            member,
            context,
            example_pool,
            infos: &infos,
        };
        let overload_count = overloads.len().max(1);

        (0..overload_count)
            .map(|index| {
                let blocks: &[ElementRef] = overloads.get(index).map_or(&[], Vec::as_slice);

                self.overload_entry(&scope, blocks, (index, overload_count))
            })
            .collect()
    }

    fn overload_infos(overloads: &[Vec<ElementRef>]) -> Vec<OverloadInfo> {
        overloads
            .iter()
            .map(|blocks| OverloadInfo {
                signature: blocks
                    .iter()
                    .flat_map(|block| signature_blocks_of(*block))
                    .map(signature_text)
                    .find(|text| !text.is_empty()),
                example_codes: blocks
                    .iter()
                    .flat_map(|block| block.select(&EXAMPLE_SELECTOR))
                    .map(code_text)
                    .collect(),
            })
            .collect()
    }

    /// One overload as a collapsible entry.
    fn overload_entry(
        &self,
        scope: &MemberScope,
        blocks: &[ElementRef],
        position: (usize, usize),
    ) -> String {
        let (index, overload_count) = position;
        let member = scope.member;

        let mut declarations = Vec::new();
        let mut first_signature = None;
        let mut obsolete = None;
        for block in blocks {
            for signature_block in signature_blocks_of(*block) {
                if obsolete.is_none() {
                    obsolete = obsolete_message(signature_block);
                }
                let html = signature_html(signature_block, scope.context);
                if !html.is_empty() {
                    declarations.push(html);
                    first_signature.get_or_insert_with(|| signature_text(signature_block));
                }
            }
        }

        let mut docs_html = blocks_html(blocks, scope.context);
        let has_own_example =
            blocks.iter().any(|block| block.select(&EXAMPLE_SELECTOR).next().is_some());
        if !has_own_example
            && let Some(signature) = &first_signature
            && let Some(shown) = self.example_for(scope, index, signature)
        {
            docs_html.push_str(&shown.block_html);
            self.example_counts.record(shown.kind);
        }

        let id = if index == 0 {
            member.anchor.clone()
        } else {
            format!("{}-overload-{index}", member.anchor)
        };
        let header_html = if declarations.is_empty() {
            let mut link = String::new();
            let _ =
                write!(link, "<a href=\"#{id}\" class=\"fn\">{}</a>", escape_html(&member.name));
            link
        } else {
            declarations.join("<br>")
        };

        views::overload_entry(OverloadEntry {
            id,
            section_class: if member.section == Section::Variants {
                "variant".to_string()
            } else {
                member.section.css_class().to_string()
            },
            extra_classes: match (overload_count > 1, index) {
                (false, _) => "",
                (true, 0) => " overload",
                (true, _) => " overload overload-next",
            }
            .to_string(),
            original_href: (index == 0).then(|| original_url(&self.model.version, &member.stem)),
            label: (overload_count > 1)
                .then(|| format!("Overload {} of {overload_count}", index + 1)),
            header_html,
            docs_html,
            obsolete,
        })
    }

    /// The example for an overload that has none of its own, in this order:
    /// 1. an official example elsewhere in the type that calls exactly this overload;
    /// 2. the same logic as a sibling overload's example, with this overload's arguments;
    /// 3. one built from the declaration alone.
    fn example_for(
        &self,
        scope: &MemberScope,
        index: usize,
        signature: &str,
    ) -> Option<ShownExample> {
        let type_entry = scope.type_entry;
        let section = scope.member.section;
        let sibling_signatures: Vec<String> =
            scope.infos.iter().filter_map(|info| info.signature.clone()).collect();

        if let Some(entry) = examples::exact_example(
            &sibling_signatures,
            signature,
            type_entry,
            &scope.member.stem,
            scope.example_pool,
        ) {
            return Some(ShownExample {
                block_html: official_block(&entry.code, &entry.source, scope.context),
                kind: ExampleKind::Official,
            });
        }

        let donors = Self::example_donors(
            type_entry,
            scope.infos,
            index,
            signature,
            &sibling_signatures,
            scope.example_pool,
        );
        if let Some(code) =
            examples::adapt_example(self.model, type_entry, section, signature, &donors)
        {
            return Some(ShownExample {
                block_html: views::generated_example(
                    highlight(&code),
                    "Example adapted by unitydoc from another overload's example; only the arguments were changed to fit this signature.".to_string(),
                ),
                kind: ExampleKind::Adapted,
            });
        }

        examples::member_example(self.model, type_entry, section, signature).map(|code| {
            ShownExample {
                block_html: views::generated_example(
                    highlight(&code),
                    "Example generated by unitydoc from the declaration; no official example exists.".to_string(),
                ),
                kind: ExampleKind::Generated,
            }
        })
    }

    /// Official examples to adapt: sibling overloads' own examples (nearest first), then
    /// examples from elsewhere in the type.
    fn example_donors(
        type_entry: &TypeEntry,
        infos: &[OverloadInfo],
        index: usize,
        signature: &str,
        sibling_signatures: &[String],
        example_pool: &[examples::PoolEntry],
    ) -> Vec<examples::Donor> {
        let mut siblings: Vec<(usize, examples::Donor)> = infos
            .iter()
            .enumerate()
            .filter(|(other, info)| {
                *other != index && info.signature.is_some() && !info.example_codes.is_empty()
            })
            .map(|(other, info)| {
                (
                    other.abs_diff(index),
                    examples::Donor {
                        signature: info.signature.clone().unwrap_or_default(),
                        codes: info.example_codes.clone(),
                    },
                )
            })
            .collect();
        siblings.sort_by_key(|(distance, _)| *distance);

        let mut donors: Vec<examples::Donor> =
            siblings.into_iter().map(|(_, donor)| donor).collect();
        donors.extend(examples::context_donors(
            sibling_signatures,
            signature,
            type_entry,
            example_pool,
        ));

        donors
    }
}
