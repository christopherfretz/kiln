//! What a reader of the written-reference dump reaches from a key (spec/ast.md
//! §18.14.11): the keys it relies on, the classes these read, the rows of all
//! of them and what the rows name. A flip test asks whether that leads to the
//! edit that flips the answer.

use std::collections::{HashMap, HashSet};

/// What follows `@` in the last place `text` names, a line and a column.
pub fn place(text: &str) -> &str {
    text.rsplit_once('@').map_or("", |(_, at)| at)
}

/// The declarations that `text`, a row, names after `->` and `found=`.
pub fn named(text: &str) -> impl Iterator<Item = &str> {
    let names = text.match_indices(" -> ").chain(text.match_indices(" found="));
    names.filter_map(|(i, start)| {
        let rest = &text[i + start.len()..];
        // A name can have spaces: `(lambda at a.cpp:1:2)@1:2`.
        let at = rest.find('@')?;
        let end = rest[at..].find(' ').map_or(rest.len(), |n| at + n);
        Some(&rest[..end])
    })
}

/// The name of the specialization `N<A>@<pos>` without its last argument list,
/// and the list.
fn specialization(class: &str) -> Option<(&str, &str)> {
    let name = class.rsplit_once('@')?.0.strip_suffix('>')?;
    let mut depth = 1;
    let open = name.rfind(|c| {
        depth += i32::from(c == '>') - i32::from(c == '<');
        depth == 0
    })?;
    Some((&name[..open], &name[open + 1..]))
}

/// The dump, by what its lines are about.
#[derive(Default)]
pub struct Record<'a> {
    /// What each key says: the field and its value.
    keys: HashMap<&'a str, Vec<(&'a str, &'a str)>>,
    /// The keys of the substitutions that are written at a token.
    written_at: HashMap<&'a str, Vec<&'a str>>,
    /// The classes that each entity read the definition of.
    reads: HashMap<&'a str, Vec<&'a str>>,
    /// The rows, with the entity that each is in.
    rows: Vec<(&'a str, &'a str)>,
    /// The rows of one specialization `N<A>@<pos>`, which its signature and
    /// its body made.
    made_in: HashMap<&'a str, Vec<&'a str>>,
}

/// The class of a list, without the word for the definition it has.
fn class(read: &str) -> &str {
    read.split_once(" from=").map_or(read, |(class, _)| class)
}

impl<'a> Record<'a> {
    pub fn new(dump: &'a str) -> Record<'a> {
        const FIELDS: [&str; 5] = [" delegation=", " reads-class=", " made=", " place=", " "];
        let mut record = Record::default();
        for line in dump.lines() {
            if let Some(key) = line.strip_prefix("keys  key=") {
                let field = FIELDS.iter().find_map(|f| Some((key.find(f)?, *f)));
                let (at, field) = field.unwrap();
                let (key, value) = (&key[..at], &key[at + field.len()..]);
                record.keys.entry(key).or_default().push((field.trim_matches([' ', '=']), value));
                if let ("place", Some(token)) =
                    (field.trim_matches([' ', '=']), value.strip_prefix("written:"))
                {
                    record.written_at.entry(place(token)).or_default().push(key);
                }
            } else if let Some(read) = line.strip_prefix("reads-class  in=") {
                let (of, read) = read.split_once(" class=").unwrap();
                let (of, _) = of.split_once(" part=").unwrap();
                record.reads.entry(of).or_default().push(class(read));
            } else if let Some((_, of)) = line.split_once(" in=") {
                let end = of.find('@').and_then(|at| Some(at + of[at..].find(' ')?));
                record.rows.push((&of[..end.unwrap_or(of.len())], line));
            } else if let Some((_, of)) = line.split_once(" spec=")
                && let Some(at) = of.find(">@").filter(|&at| !of[..at].contains('@'))
            {
                let end = of[at..].find(' ').map_or(of.len(), |n| at + n);
                record.made_in.entry(&of[..end]).or_default().push(line);
            }
        }
        record
    }

    /// The keys of the matches that selected the definition of `class`, by
    /// name: the name is the same, and the arguments are followed by the
    /// default ones, which only a key prints. The key of its base clause,
    /// which prints the elements of a pack as `pack<A, B>...`. And the keys of
    /// its default arguments.
    fn selections(&self, class: &'a str) -> impl Iterator<Item = &'a str> {
        let of = specialization(class);
        self.keys.keys().copied().filter(move |key| {
            let Some((name, arguments)) = of else { return false };
            let split = |kind: &str| {
                let rest = key.strip_prefix(kind)?.strip_prefix(name)?;
                rest.strip_prefix('@')?.split_once('<')
            };
            if let Some((at, list)) = split("base-clause:") {
                let list = list.replace("pack<", "").replace(">...", "");
                return at == place(class) && list.strip_suffix('>') == Some(arguments);
            }
            // `#1` after the list is the parameter that has the argument, and
            // the list has the arguments before it.
            if let Some((at, list)) = split("default:") {
                let list = list.rsplit_once(">#").map_or(list, |(list, _)| list);
                let rest = list.strip_prefix(arguments);
                return at == place(class)
                    && rest.is_some_and(|r| r.is_empty() || r.starts_with(", "));
            }
            let rest = split("partial:").and_then(|(_, list)| list.strip_prefix(arguments));
            rest.is_some_and(|r| r == ">" || r.starts_with(", "))
        })
    }

    /// Every line and name that the keys for which `start` holds lead to: what
    /// they were made of, the keys they rely on, the classes they and these
    /// read, and the rows of these, with the declarations and the
    /// substitutions that the rows name.
    pub fn reached(&self, start: impl Fn(&str) -> bool) -> Vec<&'a str> {
        let mut out = Vec::new();
        let mut keys: Vec<&str> = self.keys.keys().copied().filter(|k| start(k)).collect();
        let mut entities: Vec<&str> = Vec::new();
        let mut seen: HashSet<&str> = HashSet::new();
        loop {
            if let Some(key) = keys.pop() {
                if !seen.insert(key) {
                    continue;
                }
                for &(field, value) in self.keys.get(key).into_iter().flatten() {
                    match field {
                        "delegation" => keys.push(value),
                        "reads-class" => entities.push(class(value)),
                        "made" => {
                            out.push(value);
                            entities.extend(named(value));
                        }
                        _ => {}
                    }
                }
                // A closure type is named by the declaration it is written in.
                if let Some((of, _)) = key.split_once("::(lambda #") {
                    let of = of.rsplit(['<', ' ', ',']).next().unwrap().trim_end_matches("()");
                    let in_it = |r: &&(&str, &str)| r.0.split('@').next() == Some(of);
                    entities.extend(self.rows.iter().filter(in_it).map(|r| r.0));
                }
            } else if let Some(entity) = entities.pop() {
                if !seen.insert(entity) {
                    continue;
                }
                out.push(entity);
                entities.extend(self.reads.get(entity).into_iter().flatten());
                keys.extend(self.selections(entity));
                let name = entity.split('@').next().unwrap();
                let name = if name.starts_with("(lambda at") { "(lambda)" } else { name };
                // The definition of a class has its members, with their lists.
                let member = |of: &str| of.strip_prefix(name).is_some_and(|m| m.starts_with("::"));
                let members = self.reads.iter().filter(|(of, _)| name.contains('<') && member(of));
                entities.extend(members.flat_map(|(_, classes)| classes));
                let about = |of: &str| member(of) || place(of) == place(entity);
                let rows = self.rows.iter().filter(|(of, _)| about(of)).map(|&(_, row)| row);
                for row in rows.chain(self.made_in.get(entity).into_iter().flatten().copied()) {
                    out.push(row);
                    entities.extend(named(row));
                    let token = row.split('-').next().unwrap();
                    keys.extend(self.written_at.get(token).into_iter().flatten());
                }
            } else {
                return out;
            }
        }
    }
}
