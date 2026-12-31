//! Local evidence for technical uses. The spelling alone does not give a
//! dictionary word a second meaning or a different part of speech.

use provenance_macros::rule;

use crate::inflection::{self, Inflection};
use crate::word_class::{DETERMINERS, PREPOSITIONS};

/// Recognizes a technical term in a sequence of unprotected words with
/// only whitespace between them. The result covers only the term itself.
#[rule("rule_ste_technical_context")]
pub fn term_length(words: &[&str], position: usize) -> usize {
    let before = &words[..position];
    let word = words[position];
    let after = &words[position + 1..];
    if let [head, ..] = after {
        if compound(word, singular(head)) {
            return 2;
        }
    }
    if word == "drag"
        && matches!(after, ["and", "drop", rest @ ..] if accepts("drag", object(rest)))
    {
        return 3;
    }
    usize::from(noun(before, word, after) || process(before, word, after))
}

// A project noun cannot authorize an action. A direct object can start
// with a determiner or a bare plural, as in "File complaints".
pub fn wrong_role(name: &str, words: &[&str], position: usize) -> bool {
    let word = words[position];
    if name == "file" && matches!(word, "filing" | "filed") {
        return true;
    }
    let Some(next) = words.get(position + 1) else {
        return false;
    };
    let verb_position = position == 0
        || matches!(
            words[position - 1],
            "to" | "must" | "can" | "will" | "should" | "not"
        );
    matches!(name, "file" | "enter" | "filter")
        && (determiner(next) || (verb_position && word == name && next.ends_with('s')))
}

fn determiner(word: &str) -> bool {
    DETERMINERS.contains(&word) || matches!(word, "her" | "another" | "both")
}

fn singular(word: &str) -> &str {
    let word = word
        .strip_suffix("'s")
        .or_else(|| word.strip_suffix("’s"))
        .unwrap_or(word);
    match word {
        "entries" => "entry",
        "boxes" => "box",
        "addresses" => "address",
        _ if word.ends_with("ss") || word.ends_with("us") => word,
        _ => word.strip_suffix('s').unwrap_or(word),
    }
}

fn compound(modifier: &str, head: &str) -> bool {
    match head {
        "file" => [
            "backup",
            "log",
            "input",
            "output",
            "text",
            "source",
            "data",
            "config",
            "configuration",
            "settings",
            "json",
            "xml",
            "csv",
            "project",
            "script",
            "image",
            "system",
            "temporary",
            "local",
            "remote",
            "binary",
            "archive",
            "hidden",
            "saved",
            "selected",
        ]
        .contains(&modifier),
        "filter" => matches!(
            modifier,
            "jq" | "search"
                | "query"
                | "data"
                | "input"
                | "output"
                | "text"
                | "date"
                | "status"
                | "air"
        ),
        "name" => matches!(modifier, "file" | "user"),
        "path" | "format" | "extension" | "size" | "type" | "system" | "replacement" => {
            modifier == "file"
        }
        "engine" | "box" | "field" | "result" | "query" | "term" | "bar" => modifier == "search",
        "key" => [
            "enter", "return", "shift", "escape", "delete", "tab", "control", "arrow", "api",
        ]
        .contains(&modifier),
        "option" | "item" => modifier == "menu",
        "prompt" => modifier == "command",
        "application" | "program" => matches!(modifier, "computer" | "software" | "web"),
        "backup" => matches!(modifier, "database" | "system" | "file" | "data" | "disk"),
        "copy" => modifier == "backup",
        "button" => matches!(modifier, "save" | "delete" | "search" | "enter"),
        _ => false,
    }
}

fn noun(before: &[&str], word: &str, after: &[&str]) -> bool {
    let prior = before.last().copied().unwrap_or_default();
    let next = after.first().copied().unwrap_or_default();
    let noun_cue = determiner(prior)
        || PREPOSITIONS.contains(&prior)
        || prior.ends_with("'s")
        || prior.ends_with("’s");
    match singular(word) {
        "file" | "filter" => {
            !determiner(next)
                && (noun_cue
                    || matches!(before, [.., det, "provided" | "specified" | "selected" | "given"] if determiner(det))
                    || matches!(prior, "that" | "two" | "three" | "multiple" | "several")
                    || takes_file_or_filter(prior)
                    || [
                        "is", "are", "was", "were", "contains", "contain", "has", "have", "can",
                        "must",
                    ]
                    .contains(&next))
        }
        "backup" => {
            matches!(before, [.., "file" | "disk", "is", "a"])
                || matches!(
                    after,
                    [
                        "of",
                        "the" | "your" | "a",
                        "computer" | "system" | "data" | "database" | "files",
                        ..
                    ]
                )
                || matches!(before, [.., "create" | "make" | "restore" | "delete" | "save" | "load", det] if determiner(det))
                    && (next.is_empty() || PREPOSITIONS.contains(&next))
        }
        "program" | "application" => {
            noun_cue
                && (matches!(
                    before,
                    [
                        ..,
                        "open" | "close" | "start" | "run" | "install" | "launch",
                        _
                    ]
                ) || matches!(next, "reads" | "writes" | "opens" | "runs")
                    || matches!(after, [verb, rest @ ..] if process(&[], verb, rest)))
        }
        "option" => {
            matches!(before, [.., "enable" | "disable" | "select" | "deselect" | "click", det] if determiner(det))
        }
        "list" => {
            noun_cue
                && matches!(
                    after,
                    ["of", "files" | "records" | "results" | "values", ..]
                )
        }
        "enter" => matches!(prior, "press" | "hit" | "tap"),
        "base" => noun_cue && matches!(after, ["of", "the" | "a", "triangle", ..]),
        _ => false,
    }
}

fn takes_file_or_filter(word: &str) -> bool {
    const ACTIONS: &[&str] = &[
        "open", "read", "write", "save", "delete", "copy", "select", "apply", "use", "create",
        "store", "load", "filter", "modify",
    ];
    ACTIONS.contains(&word)
        || inflection::base_candidates(word)
            .iter()
            .any(|(base, ending)| *ending != Inflection::Plural && ACTIONS.contains(&base.as_str()))
}

// A past participle can follow its object in a passive clause or precede
// the noun that it modifies. A base verb needs an object, not a noun cue.
fn process(before: &[&str], word: &str, after: &[&str]) -> bool {
    let noun_position = before.last().is_some_and(|prior| determiner(prior));
    let target = object(after);
    if !noun_position && accepts(word, target) {
        return true;
    }
    inflection::base_candidates(word).iter().any(|(base, ending)| {
        match ending {
            Inflection::Plural => false,
            Inflection::ThirdPerson | Inflection::PresentParticiple => !noun_position && accepts(base, target),
            Inflection::Past => accepts(base, target)
                || (noun_position && matches!(after, [head, ..] if accepts(base, singular(head))))
                || matches!(before, [.., subject, "is" | "are" | "was" | "were" | "be" | "been"] if accepts(base, singular(subject))),
        }
    })
}

fn object<'a>(mut words: &[&'a str]) -> &'a str {
    if matches!(words, [first, ..] if determiner(first)) {
        words = &words[1..];
    }
    if matches!(
        words,
        ["new" | "current" | "old" | "valid" | "selected", ..]
    ) {
        words = &words[1..];
    }
    // The head of "data center" is not "data". Stop if an unknown word
    // could extend the object instead of ending the noun phrase.
    let (head, tail) = match words {
        [modifier, head, tail @ ..] if compound(modifier, singular(head)) => (head, tail),
        [word, tail @ ..] => (word, tail),
        [] => return "",
    };
    match tail {
        [] | ["to" | "and" | "or" | "that" | "then" | "before" | "after" | "now" | "again", ..] => {
            singular(head)
        }
        [next, ..] if PREPOSITIONS.contains(next) => singular(head),
        _ => "",
    }
}

fn accepts(verb: &str, target: &str) -> bool {
    match verb {
        "run" => matches!(
            target,
            "filter" | "program" | "application" | "command" | "script"
        ),
        "enter" | "type" => [
            "password", "passcode", "username", "name", "code", "pin", "value", "number", "text",
            "data", "command", "address", "query", "date",
        ]
        .contains(&target),
        "filter" | "sort" => [
            "result", "data", "record", "row", "entry", "file", "list", "output", "input",
            "stream", "event", "object", "array", "message", "value", "item",
        ]
        .contains(&target),
        "press" | "tap" | "click" => matches!(
            target,
            "button" | "key" | "link" | "icon" | "tab" | "menu" | "option" | "box" | "enter"
        ),
        "enable" | "disable" | "deselect" => matches!(
            target,
            "option" | "setting" | "filter" | "feature" | "button" | "box"
        ),
        "minimize" | "maximize" => target == "window",
        "clear" => matches!(
            target,
            "field" | "cache" | "screen" | "history" | "box" | "filter"
        ),
        "save" | "store" | "delete" | "copy" | "paste" | "drag" | "drop" | "load" | "encrypt"
        | "print" => [
            "file", "folder", "backup", "data", "document", "text", "record", "image", "icon",
            "message", "password", "setting", "change", "result", "output", "filter",
        ]
        .contains(&target),
        _ => false,
    }
}
