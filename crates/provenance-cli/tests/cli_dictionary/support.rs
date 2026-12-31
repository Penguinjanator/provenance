use assert_cmd::Command;
use pdf_oxide::writer::PdfWriter;
use provenance_ste100::DictionaryImport;
use std::{
    path::{Path, PathBuf},
    process::Output,
    sync::OnceLock,
};

const STATED_APPROVED_WORDS: usize = 875;
const STATED_UNAPPROVED_WORDS: usize = 1_274;
pub const APPROVED_TABLE_ROWS: usize = 878;
pub const UNAPPROVED_TABLE_ROWS: usize = 1_318;

/// One unapproved headword from the synthetic fixture. The word holds no digit
/// and no underscore, so the vocabulary check treats it as prose.
pub const UNAPPROVED_WORD: &str = "bunapprovedaaa";

/// A made-up unapproved verb from the synthetic fixture. The dictionary
/// prints only its base form.
pub const UNAPPROVED_VERB: &str = "bfrobnicate";

/// A made-up unapproved noun from the synthetic fixture.
pub const UNAPPROVED_NOUN: &str = "bzorp";

/// A made-up spelling with an approved noun entry and an unapproved verb
/// entry in the synthetic fixture.
pub const NOUN_AND_VERB_WORD: &str = "accboth";

pub fn provenance() -> Command {
    Command::new(assert_cmd::cargo::cargo_bin!("provenance"))
}

/// Builds an `init` of `repo` in scope "default" with the path prefix ".",
/// followed by `extra`.
pub fn init_command(repo: &Path, extra: &[&str]) -> Command {
    let mut command = provenance();
    command
        .args([
            "init",
            "--path",
            repo.to_str().unwrap(),
            "--scope",
            "default",
            "--path-prefix",
            ".",
        ])
        .args(extra);
    command
}

pub fn init(repo: &Path) {
    init_command(repo, &[]).assert().success();
}

/// Creates one Requirement with the index directory set on the child process.
pub fn create_requirement(
    repo: &Path,
    index_directory: &Path,
    id: &str,
    statement: &str,
) -> Output {
    provenance()
        .env("PROVENANCE_STE100_INDEX_DIR", index_directory)
        .args([
            id,
            "create",
            "--type",
            "requirement",
            "--repo",
            repo.to_str().unwrap(),
            "--scope",
            "default",
            "--statement",
            statement,
            "--format",
            "json",
        ])
        .output()
        .unwrap()
}

pub fn reference_path(repo: &Path) -> PathBuf {
    repo.join(".provenance")
        .join("state")
        .join("dictionary.json")
}

/// Writes the project dictionary reference without touching the environment.
pub fn write_reference(repo: &Path, dictionary: &DictionaryImport) {
    let path = reference_path(repo);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        serde_json::to_vec_pretty(&dictionary.identity).unwrap(),
    )
    .unwrap();
}

/// The analyzer findings of one `check --statement --format json` run, in
/// the `{data: {findings}}` shape of the statement check route.
pub fn statement_report(output: &Output) -> serde_json::Value {
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let findings = report["categories"][0]["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|finding| finding.get("detail").cloned())
        .collect::<Vec<_>>();
    serde_json::json!({"data": {"findings": findings}})
}

pub fn error_json(output: &Output) -> serde_json::Value {
    let stderr = String::from_utf8(output.stderr.clone()).unwrap();
    // A JSON-mode record command prints the refusal object bare.
    serde_json::from_str::<serde_json::Value>(stderr.trim_end()).unwrap()["error"].clone()
}

/// The synthetic Issue 9 PDF uses artificial entries, including test homographs.
pub fn dictionary_pdf() -> &'static [u8] {
    static PDF: OnceLock<Vec<u8>> = OnceLock::new();
    PDF.get_or_init(|| build_pdf(APPROVED_TABLE_ROWS, UNAPPROVED_TABLE_ROWS))
}

pub fn imported_dictionary() -> &'static DictionaryImport {
    static DICTIONARY: OnceLock<DictionaryImport> = OnceLock::new();
    DICTIONARY.get_or_init(|| {
        provenance_ste100::import_dictionary(dictionary_pdf())
            .expect("the synthetic dictionary must import")
    })
}

struct FixtureEntry {
    word: String,
    meaning: String,
    ste: String,
    non_ste: String,
}

/// Maps an index to three letters, so no headword holds a digit.
fn alpha_suffix(index: usize) -> String {
    const LETTERS: &[u8; 26] = b"abcdefghijklmnopqrstuvwxyz";
    let mut suffix = [b'a'; 3];
    let mut value = index;
    for slot in suffix.iter_mut().rev() {
        *slot = LETTERS[value % 26];
        value /= 26;
    }
    String::from_utf8(suffix.to_vec()).expect("the suffix holds ASCII letters")
}

fn approved_entry(index: usize) -> FixtureEntry {
    let headword = if index + 1 == APPROVED_TABLE_ROWS {
        NOUN_AND_VERB_WORD.to_uppercase()
    } else {
        format!("AAPPROVED{}", alpha_suffix(index).to_uppercase())
    };
    FixtureEntry {
        word: format!("{headword} (n)"),
        meaning: "A meaning".to_owned(),
        ste: "USE THE ITEM.".to_owned(),
        non_ste: String::new(),
    }
}

fn unapproved_entry(index: usize) -> FixtureEntry {
    let (headword, part_of_speech) = match index {
        0 => ("attach".to_owned(), "n"),
        1 => (NOUN_AND_VERB_WORD.to_owned(), "v"),
        index if index + 1 == UNAPPROVED_TABLE_ROWS => ("filter".to_owned(), "v"),
        index if index + 2 == UNAPPROVED_TABLE_ROWS => ("file".to_owned(), "v"),
        index if index + 3 == UNAPPROVED_TABLE_ROWS => ("enter".to_owned(), "v"),
        index if index + 4 == UNAPPROVED_TABLE_ROWS => ("claim".to_owned(), "n"),
        index if index + 5 == UNAPPROVED_TABLE_ROWS => (UNAPPROVED_NOUN.to_owned(), "n"),
        index if index + 6 == UNAPPROVED_TABLE_ROWS => (UNAPPROVED_VERB.to_owned(), "v"),
        index => (format!("bunapproved{}", alpha_suffix(index - 2)), "n"),
    };
    FixtureEntry {
        word: format!("{headword} ({part_of_speech})"),
        meaning: "ITEM (n)".to_owned(),
        ste: "USE THE ITEM.".to_owned(),
        non_ste: format!("Use the {headword} item."),
    }
}

fn build_pdf(approved: usize, unapproved: usize) -> Vec<u8> {
    let mut writer = PdfWriter::new();
    let entries = (0..approved)
        .map(approved_entry)
        .chain((0..unapproved).map(unapproved_entry));
    let mut entries = entries.peekable();
    let mut page_number = 1;

    while entries.peek().is_some() {
        let mut page = writer.add_page(612.0, 792.0);
        page.add_text(
            "ASD-STE100 Simplified Technical English",
            72.0,
            770.0,
            "Helvetica",
            9.0,
        )
        .add_text("Word", 72.0, 745.0, "Helvetica", 8.0)
        .add_text("Approved", 180.0, 745.0, "Helvetica", 8.0)
        .add_text("STE", 310.0, 745.0, "Helvetica", 8.0)
        .add_text("Non-STE", 440.0, 745.0, "Helvetica", 8.0)
        .add_text(
            &format!("Page 2-1-X{page_number}"),
            72.0,
            20.0,
            "Helvetica",
            8.0,
        )
        .add_text("Issue 9", 500.0, 20.0, "Helvetica", 8.0)
        .add_text(
            &format!("{STATED_APPROVED_WORDS} approved words {STATED_UNAPPROVED_WORDS} words"),
            250.0,
            760.0,
            "Helvetica",
            7.0,
        );

        for row in 0u8..35 {
            let Some(entry) = entries.next() else {
                break;
            };
            let y = f32::from(row).mul_add(-19.0, 725.0);
            page.add_text(&entry.word, 72.0, y, "Helvetica-Bold", 8.0)
                .add_text(&entry.non_ste, 440.0, y, "Helvetica", 8.0)
                .add_text(&entry.meaning, 164.0, y, "Helvetica", 8.0)
                .add_text(&entry.ste, 310.0, y, "Helvetica", 8.0);
        }

        page_number += 1;
    }

    writer.finish().expect("build the synthetic PDF")
}

/// Writes the project dictionary reference with a list of technical names.
pub fn write_reference_with_technical_names(
    repo: &Path,
    dictionary: &DictionaryImport,
    technical_names: &[&str],
) {
    let mut reference = serde_json::to_value(&dictionary.identity).unwrap();
    reference["technical_names"] = serde_json::json!(technical_names);
    let path = reference_path(repo);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, serde_json::to_vec_pretty(&reference).unwrap()).unwrap();
}

/// A dictionary reference that stops in the name of its third field. It holds
/// a technical name that a write must not lose.
pub fn half_reference() -> String {
    format!(r#"{{"technical_names": ["{UNAPPROVED_WORD}"], "issue": 9, "source_sha"#)
}

/// The parse message of [`half_reference`].
pub const HALF_REFERENCE_MESSAGE: &str = "EOF while parsing a string";

/// The repair that each answer gives for a reference that does not parse.
pub const REFERENCE_REPAIR: &str =
    "get the file again from git or correct its JSON, and then do the command again";

/// The text of the problem of a reference whose first line does not parse
/// with `message`.
pub fn reference_problem(message: &str) -> String {
    format!("dictionary.json line 1: {message}; {REFERENCE_REPAIR}")
}

/// The standard error of a write that refuses a reference whose first line
/// does not parse with `message`.
pub fn reference_refusal(message: &str) -> String {
    format!("Error: {}\n", reference_problem(message))
}

/// The names in `directory`, sorted, or no names when it does not exist.
pub fn file_names(directory: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// The exit code, the JSON on standard output and the text on standard error.
pub fn answer(output: &Output) -> (Option<i32>, serde_json::Value, String) {
    let stdout = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "stdout must be JSON: {error}: {}",
            String::from_utf8_lossy(&output.stdout)
        )
    });
    (
        output.status.code(),
        stdout,
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// A repository with no entry at its dictionary reference path, an empty
/// machine index directory, and the fixture PDF.
pub struct ReferenceProject {
    _scratch: tempfile::TempDir,
    pub repo: PathBuf,
    pub index_directory: PathBuf,
    pdf: PathBuf,
}

impl ReferenceProject {
    pub fn empty() -> Self {
        let scratch = tempfile::tempdir().unwrap();
        let repo = scratch.path().join("repo");
        let index_directory = scratch.path().join("index");
        let pdf = scratch.path().join("dictionary.pdf");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::create_dir_all(&index_directory).unwrap();
        std::fs::write(&pdf, dictionary_pdf()).unwrap();
        init_command(&repo, &[])
            .env("PROVENANCE_STE100_INDEX_DIR", &index_directory)
            .assert()
            .success();
        assert!(std::fs::symlink_metadata(reference_path(&repo)).is_err());
        Self {
            _scratch: scratch,
            repo,
            index_directory,
            pdf,
        }
    }

    /// A project whose dictionary reference holds `contents`.
    pub fn with_reference(contents: &str) -> Self {
        let project = Self::empty();
        std::fs::write(project.reference(), contents).unwrap();
        project
    }

    pub fn reference(&self) -> PathBuf {
        reference_path(&self.repo)
    }

    pub fn repo(&self) -> &str {
        self.repo.to_str().unwrap()
    }

    /// Runs `provenance` with `arguments` and the machine index directory of
    /// the project.
    pub fn run(&self, arguments: &[&str]) -> Output {
        provenance()
            .env("PROVENANCE_STE100_INDEX_DIR", &self.index_directory)
            .args(arguments)
            .output()
            .unwrap()
    }

    pub fn import(&self) -> Output {
        let pdf = self.pdf.to_str().unwrap();
        self.run(&["dictionary", "import", "--pdf", pdf, "--repo", self.repo()])
    }

    pub fn init(&self) -> Output {
        init_command(&self.repo, &["--ste-pdf", self.pdf.to_str().unwrap()])
            .env("PROVENANCE_STE100_INDEX_DIR", &self.index_directory)
            .output()
            .unwrap()
    }

    pub fn status(&self) -> (Option<i32>, serde_json::Value, String) {
        answer(&self.run(&[
            "dictionary",
            "status",
            "--repo",
            self.repo(),
            "--format",
            "json",
        ]))
    }

    /// The JSON check of a statement with an unapproved word, with `extra`
    /// arguments.
    pub fn statement_check(&self, extra: &[&str]) -> (Option<i32>, serde_json::Value, String) {
        let statement = format!("The {UNAPPROVED_WORD} item stops.");
        let mut arguments = vec!["check", "--repo", self.repo(), "--statement", &statement];
        arguments.extend_from_slice(extra);
        arguments.extend_from_slice(&["--format", "json"]);
        answer(&self.run(&arguments))
    }

    /// The exit code and standard error of a refused write, the bytes of the
    /// reference after it, and the names in the index directory.
    pub fn refusal(&self, output: &Output) -> (Option<i32>, String, String, Vec<String>) {
        (
            output.status.code(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
            std::fs::read_to_string(self.reference()).unwrap(),
            file_names(&self.index_directory),
        )
    }
}

/// The dictionary status of `project` when its reference cannot load with
/// `problem`.
pub fn unloaded_status(
    project: &ReferenceProject,
    problem: &str,
) -> (Option<i32>, serde_json::Value, String) {
    let status = serde_json::json!({
        "referenced": true,
        "index_directory": project.index_directory.display().to_string(),
        "index_present": false,
        "analyzer": "built_in_rules",
        "load_problem": problem,
    });
    (Some(0), status, String::new())
}

/// The statement check when the reference cannot load with `problem`: a
/// warning that Rule 1.1 did not run, and no finding for the unapproved word.
pub fn unloaded_check(problem: &str) -> (Option<i32>, serde_json::Value, String) {
    let check = serde_json::json!({"categories": [{
        "category": "statements",
        "status": "findings",
        "findings": [{"message": format!("ASD-STE100 Rule 1.1 did not run: {problem}")}],
    }]});
    (Some(0), check, String::new())
}

/// The strict statement check when the reference cannot load with
/// `problem`: the statements category cannot run, its reason is the problem,
/// and the check fails with the same text in its refusal object.
pub fn unloaded_strict_check(problem: &str) -> (Option<i32>, serde_json::Value, String) {
    let check = serde_json::json!({"categories": [{
        "category": "statements",
        "status": "unavailable",
        "findings": [],
        "unavailable_reason": problem,
    }]});
    let refusal = serde_json::json!({
        "error": {"kind": "operation_failed", "message": problem},
        "meta": {},
    });
    (Some(1), check, format!("{refusal}\n"))
}
