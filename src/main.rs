//! unitydoc: generates a rustdoc-style static site from Unity's offline docs.
//!
//! Configuration is by environment variable only: `UNITYDOC_ROOT` (required, the unzipped
//! docs), `UNITYDOC_OUT` (output folder) and `UNITYDOC_STRICT` (fail on soft failures).

mod assets;
mod docs;
mod examples;
mod images;
mod kind;
mod linkcheck;
mod model;
mod render;
mod source;
mod toc;
mod unity_html;
mod views;
mod web_assets;

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Instant;

/// How many table-of-contents pages are tried when looking for the Unity version.
const VERSION_PROBE_PAGES: usize = 50;

/// How many entries of each problem list are printed.
const REPORT_LIMIT: usize = 5;

/// License files that travel with the generated site.
const LICENSE_FILES: [(&str, &str); 3] = [
    ("LICENSE", include_str!("../LICENSE")),
    ("THIRD-PARTY-NOTICES.md", include_str!("../THIRD-PARTY-NOTICES.md")),
    ("UNITY-COMPANION-LICENSE.txt", include_str!("../UNITY-COMPANION-LICENSE.txt")),
];

/// Read an environment variable, treating an empty value as unset.
fn env_setting(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// Bytes as megabytes, for the report only (the precision loss above 2^52 bytes is irrelevant).
#[allow(clippy::cast_precision_loss)]
fn megabytes(bytes: usize) -> f64 {
    bytes as f64 / 1e6
}

/// Write the license files into the output (the footer links to them).
fn write_licenses(output_dir: &Path) -> Result<()> {
    for (name, text) in LICENSE_FILES {
        std::fs::write(output_dir.join(name), text)?;
    }

    Ok(())
}

/// The Unity version, from the canonical link of the first page that has one.
fn detect_version(source: &source::Source, table_of_contents: &toc::TableOfContents) -> String {
    table_of_contents
        .pages
        .iter()
        .take(VERSION_PROBE_PAGES)
        .find_map(|page| {
            let path = source.script_reference.join(format!("{}.html", page.link));
            let html = std::fs::read_to_string(path).ok()?;

            unity_html::canonical_version(&html)
        })
        .unwrap_or_else(|| "unknown".into())
}

/// Print how many examples of each kind were added to overloads that had none.
fn report_examples(site: &render::Site) {
    println!(
        "examples added: {} official, {} adapted, {} generated",
        site.example_counts.official.load(Ordering::Relaxed),
        site.example_counts.adapted.load(Ordering::Relaxed),
        site.example_counts.generated.load(Ordering::Relaxed)
    );
}

/// Print the most frequent internal links that could not be resolved.
fn report_unresolved_links(site: &render::Site) {
    let unresolved = site.unresolved_links.lock().unwrap();
    let occurrences: usize = unresolved.values().sum();

    println!("unresolved internal links: {} distinct, {occurrences} occurrences", unresolved.len());

    let mut most_frequent: Vec<_> = unresolved.iter().collect();
    most_frequent.sort_by(|left, right| right.1.cmp(left.1).then(left.0.cmp(right.0)));
    for (stem, count) in most_frequent.iter().take(REPORT_LIMIT) {
        println!("  {count:>5}  {stem}");
    }
}

/// Print the model's size and the output paths that would collide on case-insensitive disks.
fn report_model(model: &model::Model, started: Instant) {
    let member_count: usize = model.types.iter().map(|type_entry| type_entry.members.len()).sum();

    println!(
        "pass 1: version {}, {} namespaces, {} types, {member_count} members, {} links, {} missing files, {:.2}s",
        model.version,
        model.namespaces.len(),
        model.types.len(),
        model.links.len(),
        model.missing_files,
        started.elapsed().as_secs_f32()
    );
    if !model.case_collisions.is_empty() {
        println!(
            "warning: {} case-only output collisions, e.g. {}",
            model.case_collisions.len(),
            model.case_collisions[0]
        );
    }
}

/// Print what the page and image passes wrote and what failed.
fn report_site(site: &render::Site, images: &images::Images, started: Instant) {
    println!(
        "pass 2: {} pages, {:.1} MB, {} failed pages, {} members without a page, {:.2}s",
        site.pages_written.load(Ordering::Relaxed),
        megabytes(site.bytes_written.load(Ordering::Relaxed)),
        site.failed_pages.load(Ordering::Relaxed),
        site.failed_members.load(Ordering::Relaxed),
        started.elapsed().as_secs_f32()
    );
    println!(
        "images: {} copied, {} deduped, {} missing, {:.1} MB",
        images.copied.load(Ordering::Relaxed),
        images.deduped.load(Ordering::Relaxed),
        images.missing_count(),
        megabytes(images.bytes.load(Ordering::Relaxed))
    );
    for missing in images.missing().iter().take(REPORT_LIMIT) {
        println!("  missing image: {missing}");
    }
}

/// Print the link check result.
fn report_link_check(report: &linkcheck::Report, started: Instant) {
    println!(
        "linkcheck: {} files, {} local links, {} broken, {:.2}s",
        report.files,
        report.links,
        report.broken.len(),
        started.elapsed().as_secs_f32()
    );
    for broken in report.broken.iter().take(REPORT_LIMIT) {
        println!("  broken: {broken}");
    }
}

fn main() -> Result<()> {
    let root = env_setting("UNITYDOC_ROOT")
        .context("set UNITYDOC_ROOT to the unzipped Unity Documentation folder")?;
    let source = source::Source::locate(&PathBuf::from(root))?;
    let output_dir =
        PathBuf::from(env_setting("UNITYDOC_OUT").unwrap_or_else(|| "target/doc".into()));

    let started = Instant::now();
    let table_of_contents = toc::parse(&std::fs::read_to_string(source.toc_json())?)?;
    println!(
        "toc: {} namespaces, {} pages, {:.2}s",
        table_of_contents.namespaces.len(),
        table_of_contents.pages.len(),
        started.elapsed().as_secs_f32()
    );

    let version = detect_version(&source, &table_of_contents);
    let pass_one_started = Instant::now();
    let model = model::Model::build(&table_of_contents, &source.script_reference, &version);
    report_model(&model, pass_one_started);

    let assets = assets::Assets::load()?;
    std::fs::create_dir_all(&output_dir)?;
    let static_file_count = assets.copy_to(&output_dir)?;
    write_licenses(&output_dir)?;
    println!(
        "assets: {static_file_count} rustdoc files copied from {}",
        assets.directory.display()
    );

    let pass_two_started = Instant::now();
    let images = images::Images::new(&source.script_reference, &output_dir);
    let site = render::Site::new(&model, &source, &output_dir, &assets, &images);
    site.render_all();
    report_site(&site, &images, pass_two_started);
    report_examples(&site);
    report_unresolved_links(&site);

    let link_check_started = Instant::now();
    let report = linkcheck::check(&output_dir);
    report_link_check(&report, link_check_started);

    // Strict mode (for tests): any soft failure becomes an error.
    if env_setting("UNITYDOC_STRICT").is_some() {
        let problems = site.failed_pages.load(Ordering::Relaxed)
            + site.failed_members.load(Ordering::Relaxed)
            + model.missing_files
            + images.missing_count()
            + report.broken.len();
        if problems > 0 {
            bail!("UNITYDOC_STRICT: {problems} problems (see the counts above)");
        }
    }

    Ok(())
}
