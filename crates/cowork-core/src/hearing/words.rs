//! The words of a project, in what was said about it.
//!
//! The model writes what it hears, and somebody who speaks Russian says a term by its
//! Russian sound: «ребейз ветки фичер логин». Here the terms get their own spelling back,
//! and so do the names of the project's branches. It is a guess, and is made only where
//! a sentence without a term in it is unlikely to be meant.

use crate::work::copy::command;
use std::collections::HashSet;
use std::path::Path;

/// Terms with the ways they are said and heard. What is written in Cyrillic by those who
/// write it, such as «коммит» and «сервер», is not here. A `*` at the end is for the cases
/// of a noun.
const TERMS: &[(&str, &[&str])] = &[
    ("rebase", &["ребейз*", "рибейз*", "ребэйз*", "ребейс*"]),
    ("pull request", &["пул реквест*", "пулл реквест*", "пулреквест*"]),
    ("merge request", &["мерж реквест*", "мердж реквест*"]),
    ("cherry-pick", &["черри пик*", "черрипик*", "чери пик*"]),
    ("hotfix", &["хотфикс*", "хот фикс*"]),
    ("stash", &["стэш*", "стеш*"]),
    ("docker compose", &["докер компоуз*", "докер композ*", "докер компос*", "доктор композ*", "доктор компоуз*"]),
    ("Docker", &["докер*"]),
    ("Kubernetes", &["кубернетес*", "кубернетис*"]),
    ("Postgres", &["постгрес*", "постгре", "посгрес*"]),
    ("Redis", &["редис"]),
    ("SQLite", &["эскьюлайт*", "скулайт*"]),
    ("Playwright", &["плейрайт*", "плэйрайт*", "плей райт*"]),
    ("Vitest", &["витест*"]),
    ("Vite", &["вайт", "вит"]),
    ("ESLint", &["еслинт*", "и эс линт*"]),
    ("TypeScript", &["тайпскрипт*", "тайп скрипт*"]),
    ("JavaScript", &["джаваскрипт*", "джава скрипт*"]),
    ("Python", &["пайтон*"]),
    ("Rust", &["раст", "расте", "раста"]),
    ("React", &["реакт", "реакте", "реакта"]),
    ("Node.js", &["нод джей эс", "нода джей эс"]),
    ("Tauri", &["таури"]),
    ("GitHub Actions", &["гитхаб экшен*", "гитхаб экшн*", "гитхаб экшенс*", "гитхаб экшнс*", "гитхаб экшонс*"]),
    ("GitHub", &["гитхаб*", "гит хаб*"]),
    ("GitLab", &["гитлаб*", "гит лаб*"]),
    ("Jira", &["джира", "джиру", "джире", "джиры", "жира", "жиру", "жире"]),
    ("Claude Code", &["клод код*", "клауд код*"]),
    ("Claude", &["клод"]),
    ("Codex", &["кодекс cli"]),
    ("README", &["ридми", "редми", "рид ми", "ред ми"]),
    ("npm", &["энпиэм", "энпием", "эн пи эм", "нпм", "энпим", "энпээм"]),
    ("pnpm", &["пиэнпиэм", "пи эн пи эм", "пнпм"]),
    ("API", &["апи", "эйпиай", "эй пи ай"]),
    ("UI", &["юай", "ю ай"]),
    ("CI", &["сиай", "си ай"]),
    ("JSON", &["джейсон*", "джсон*"]),
    ("YAML", &["ямл*", "ямал"]),
    ("SQL", &["эскуэль", "эс кью эль"]),
    ("SSH", &["эсэсэйч", "эс эс эйч", "ссш"]),
    ("URL", &["урл*", "юрл*"]),
    ("localhost", &["локалхост*", "локал хост*"]),
    ("webhook", &["вебхук*", "веб хук*"]),
    ("backend", &["бэк энд*"]),
    ("dev", &["дев", "дэв"]),
    ("main", &["мейн", "мэйн"]),
    ("staging", &["стейджинг*", "стейдж", "стейдже"]),
    ("feature", &["фичер", "фиче"]),
];

const CASES: &[&str] = &["", "а", "у", "ом", "е", "ы", "и", "ов", "ам", "ами", "ах"];

/// What a branch is called before it is named, in any of its cases.
const BRANCH: &[&str] = &["ветк", "веток", "бранч", "бренч", "branch"];

/// `text` with the terms and `names` in it as they are written.
pub fn mend(text: &str, names: &[String]) -> String {
    let mut words = split(text);
    named(&mut words, names);
    termed(&mut words);
    words.iter().flat_map(|w| [w.before.as_str(), w.word.as_str()]).collect()
}

struct Word {
    /// What stands between it and the one before.
    before: String,
    word: String,
    /// It is as it should be.
    done: bool,
}

/// The words of a text. The last may be empty, with what ends the text before it.
fn split(text: &str) -> Vec<Word> {
    let mut words = vec![Word { before: String::new(), word: String::new(), done: false }];
    for c in text.chars() {
        let last = words.last_mut().expect("there is one");
        if c.is_alphanumeric() {
            last.word.push(c);
        } else if last.word.is_empty() {
            last.before.push(c);
        } else {
            words.push(Word { before: c.into(), word: String::new(), done: false });
        }
    }
    words
}

/// Whether `n` words from `at` on are one thing: nothing but spaces and hyphens in between.
fn together(words: &[Word], at: usize, n: usize) -> bool {
    at + n <= words.len()
        && words[at..at + n].iter().enumerate().all(|(i, w)| {
            !w.done && !w.word.is_empty() && (i == 0 || w.before.chars().all(|c| matches!(c, ' ' | '-' | '/' | '_')))
        })
}

fn put(words: &mut Vec<Word>, at: usize, n: usize, what: &str) {
    words[at].word = what.to_string();
    words[at].done = true;
    words.drain(at + 1..at + n);
}

fn termed(words: &mut Vec<Word>) {
    for at in 0..words.len() {
        // The longest first, so that «докер компоуз» is not Docker with something after it.
        for n in (1..=4).rev() {
            if at >= words.len() || !together(words, at, n) {
                continue;
            }
            let said = words[at..at + n].iter().map(|w| w.word.to_lowercase().replace('ё', "е")).collect::<Vec<_>>().join(" ");
            let is = |how: &&str| match how.strip_suffix('*') {
                Some(stem) => said.strip_prefix(stem).is_some_and(|end| CASES.contains(&end)),
                None => said == **how,
            };
            if let Some((written, _)) = TERMS.iter().find(|(_, ways)| ways.iter().any(is)) {
                put(words, at, n, written);
                break;
            }
        }
    }
}

/// The names of branches. One of several words is found wherever it is said. One of a
/// single word may be a word of the language as well, so it is one only where a branch is
/// spoken of.
fn named(words: &mut Vec<Word>, names: &[String]) {
    let names: Vec<(&str, usize, Vec<char>)> = names
        .iter()
        .filter_map(|name| {
            let parts: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).filter(|p| !p.is_empty()).collect();
            let sound: Vec<char> = parts.iter().flat_map(|p| sound(p)).collect();
            (parts.len() <= 6 && sound.len() >= 4).then_some((name.as_str(), parts.len(), sound))
        })
        .collect();
    let mut at = 0;
    while at < words.len() {
        let spoken_of = at > 0 && {
            let before = words[at - 1].word.to_lowercase();
            BRANCH.iter().any(|b| before.starts_with(b))
        };
        let mut best: Option<(usize, usize, &str)> = None;
        for n in 1..=7 {
            if !together(words, at, n) {
                break;
            }
            let heard: Vec<char> = words[at..at + n].iter().flat_map(|w| sound(&w.word)).collect();
            for (name, parts, sound) in &names {
                if !spoken_of && (*parts < 2 || n != *parts || sound.len() < 7) || n.abs_diff(*parts) > 1 {
                    continue;
                }
                let off = distance(&heard, sound);
                // One sound in five may be another, or in four where it is said to be a
                // branch, and the first may not.
                if off * if spoken_of { 4 } else { 5 } <= sound.len() && heard.first() == sound.first() && best.is_none_or(|(least, _, _)| off < least) {
                    best = Some((off, n, name));
                }
            }
        }
        if let Some((_, n, name)) = best {
            put(words, at, n, name);
        }
        at += 1;
    }
}

/// How a word sounds, roughly enough for its English spelling and its Russian one to be
/// the same: every vowel is one, and so are the consonants that are taken for each other.
fn sound(word: &str) -> Vec<char> {
    let word: Vec<char> = word.to_lowercase().chars().collect();
    let mut out: Vec<char> = Vec::new();
    let mut at = 0;
    while at < word.len() {
        let rest = |s: &str| s.chars().enumerate().all(|(i, c)| word.get(at + i) == Some(&c));
        let (as_heard, taken): (&str, usize) = if let Some((s, h)) = PAIRS.iter().find(|(s, _)| rest(s)) {
            (h, s.chars().count())
        } else {
            let h = match word[at] {
                // Not said at the end of an English word.
                'e' if at + 1 == word.len() && at > 1 => "",
                'a' | 'e' | 'i' | 'o' | 'u' | 'y' | 'а' | 'е' | 'ё' | 'и' | 'о' | 'у' | 'ы' | 'э' | 'ю' | 'я' | 'й' => "*",
                'b' | 'б' | 'p' | 'п' => "п",
                'c' | 'k' | 'q' | 'к' | 'g' | 'г' => "к",
                'd' | 'д' | 't' | 'т' => "т",
                'f' | 'ф' | 'v' | 'w' | 'в' => "ф",
                'h' | 'х' => "х",
                'j' | 'ж' | 'ш' | 'щ' | 'ч' => "ш",
                'l' | 'л' => "л",
                'm' | 'м' => "м",
                'n' | 'н' => "н",
                'r' | 'р' => "р",
                's' | 'z' | 'с' | 'з' | 'ц' => "с",
                'x' => "кс",
                'ь' | 'ъ' => "",
                c => {
                    out.push(c);
                    ""
                }
            };
            (h, 1)
        };
        for c in as_heard.chars() {
            // Doubled letters are one sound.
            if out.last() != Some(&c) {
                out.push(c);
            }
        }
        at += taken;
    }
    out
}

const PAIRS: &[(&str, &str)] = &[
    ("tion", "ш*н"), ("ture", "ш*р"), ("igh", "*"), ("sch", "ск"), ("дж", "ш"), ("sh", "ш"), ("ch", "ш"), ("ck", "к"), ("ph", "ф"), ("th", "т"), ("wh", "ф"), ("кс", "кс"),
];

/// How many letters are to be changed, put in or left out.
fn distance(a: &[char], b: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut corner = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let next = (corner + usize::from(x != y)).min(row[j] + 1).min(row[j + 1] + 1);
            corner = std::mem::replace(&mut row[j + 1], next);
        }
    }
    row[b.len()]
}

/// The branches of the project in a folder, the ones worked on last first.
pub fn of(folder: &Path) -> Vec<String> {
    let refs = ["for-each-ref", "--sort=-committerdate", "--count=300", "--format=%(refname)", "refs/heads", "refs/remotes"];
    let Ok(out) = command(folder, &refs).output() else { return Vec::new() };
    let mut seen = HashSet::new();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|r| r.strip_prefix("refs/heads/").or_else(|| r.strip_prefix("refs/remotes/")?.split_once('/').map(|(_, b)| b)))
        .filter(|b| *b != "HEAD" && seen.insert(b.to_string()))
        .map(String::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mended(text: &str) -> String {
        let names = ["dev", "main", "feature/login", "fix-header", "issue-512-flaky-tests", "status", "dark-theme"].map(String::from);
        mend(text, &names)
    }

    /// As the model heard them, from two voices.
    #[test]
    fn terms_and_branches_are_written_as_they_are_spelled() {
        for (heard, written) in [
            ("Сделай ребейз ветки фичер логин на дев и открой пул реквест.", "Сделай rebase ветки feature/login на dev и открой pull request."),
            ("Сделай ребейз ветки фича логин на дев и открой пул реквест.", "Сделай rebase ветки feature/login на dev и открой pull request."),
            ("Запусти доктор композ и посмотри логи контейнера.", "Запусти docker compose и посмотри логи контейнера."),
            ("Добавь в ветку fix head тест на плейрайт и обнови редми.", "Добавь в ветку fix-header тест на Playwright и обнови README."),
            ("В гитхаб экшенс упал тест, дело в кэше энпиэм", "В GitHub Actions упал тест, дело в кэше npm"),
            ("посмотри на дарк тему", "посмотри на dark-theme"),
        ] {
            assert_eq!(mended(heard), written);
        }
    }

    #[test]
    fn what_has_no_term_in_it_is_left_as_it_was_said() {
        for said in [
            "Проверь, пожалуйста, сборку и скажи, что сломалось.",
            "Какой сейчас статус? Дай короткий ответ — без кода.",
            "Мне нужен мастер на час, девять человек и майский день.",
            "Fix the header, and then look at the login page.",
            "",
            "…",
        ] {
            assert_eq!(mended(said), said);
        }
    }

    #[test]
    fn a_branch_of_one_word_is_one_where_a_branch_is_spoken_of() {
        assert_eq!(mended("проверь ветку статус"), "проверь ветку status");
        assert_eq!(mended("проверь статус"), "проверь статус");
    }

    #[test]
    fn a_term_does_not_go_over_the_end_of_a_sentence() {
        assert_eq!(mended("Это пул. Реквест потом"), "Это пул. Реквест потом");
        assert_eq!(mended("останови докеры, потом постгреса"), "останови Docker, потом Postgres");
    }

    #[test]
    fn the_branches_are_the_local_ones_and_the_remote_ones_once() {
        let (_kept, shop) = crate::work::copy::tests::project();
        for args in [&["branch", "feature/login"][..], &["update-ref", "refs/remotes/origin/feature/login", "HEAD"], &["update-ref", "refs/remotes/origin/far", "HEAD"]] {
            crate::work::copy::tests::run(&shop, args);
        }
        let all = of(&shop);
        assert!(all.contains(&"far".to_string()) && all.iter().filter(|b| *b == "feature/login").count() == 1, "{all:?}");
        assert_eq!(of(Path::new("/nowhere")), Vec::<String>::new());
    }
}
