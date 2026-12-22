use std::collections::HashSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use iced::widget::{
    button, column, container, pick_list, row, scrollable, text, text_input, toggler,
};
use iced::{Element, Fill};

#[derive(Debug, Clone)]
pub enum Message {
    Back,
    Stay,
    Discard,
    Undo,
    Insert(Option<usize>, InsertRow),
    ToggleInsertMenu(InsertAnchor),
    EditNote(usize, String),
    Delete(usize),
    Search(String),
    Key(usize, String),
    Kind(usize, Kind),
    Value(usize, String),
    Comment(usize, bool),
    TogglePassword(usize),
    Save,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsertAnchor {
    Row(usize),
    Empty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsertRow {
    VariableAbove,
    VariableBelow,
    NoteAbove,
    NoteBelow,
}

impl InsertRow {
    const OPTIONS: [Self; 4] = [
        Self::VariableAbove,
        Self::VariableBelow,
        Self::NoteAbove,
        Self::NoteBelow,
    ];

    fn is_below(self) -> bool {
        matches!(self, Self::VariableBelow | Self::NoteBelow)
    }

    fn new_row(self) -> DraftRow {
        match self {
            Self::VariableAbove | Self::VariableBelow => DraftRow::Variable(Variable {
                key: String::new(),
                kind: Kind::String,
                value: String::new(),
                commented: false,
            }),
            Self::NoteAbove | Self::NoteBelow => DraftRow::Note(String::new()),
        }
    }
}

impl std::fmt::Display for InsertRow {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::VariableAbove => "Add variable arriba",
            Self::VariableBelow => "Add variable abajo",
            Self::NoteAbove => "Add comentario arriba",
            Self::NoteBelow => "Add comentario abajo",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    String,
    Boolean,
    Integer,
    Decimal,
    Password,
}

impl Kind {
    const ALL: [Self; 5] = [
        Self::String,
        Self::Boolean,
        Self::Integer,
        Self::Decimal,
        Self::Password,
    ];

    fn infer(key: &str, value: &str, quoted: bool) -> Self {
        let key = key.to_ascii_uppercase();
        if key
            .split('_')
            .any(|part| matches!(part, "PASSWORD" | "PASSWD" | "SECRET" | "TOKEN"))
            || key.ends_with("API_KEY")
            || key.ends_with("PRIVATE_KEY")
        {
            Self::Password
        } else if quoted {
            Self::String
        } else if value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("false") {
            Self::Boolean
        } else if value.parse::<i64>().is_ok() {
            Self::Integer
        } else if value.parse::<f64>().is_ok_and(f64::is_finite) {
            Self::Decimal
        } else {
            Self::String
        }
    }

    fn encode(self, value: &str) -> Option<String> {
        match self {
            Self::Boolean => value
                .to_ascii_lowercase()
                .parse::<bool>()
                .ok()
                .map(|v| v.to_string()),
            Self::Integer if value.parse::<i64>().is_ok() => Some(value.to_owned()),
            Self::Decimal if value.parse::<f64>().is_ok_and(f64::is_finite) => {
                Some(value.to_owned())
            }
            Self::Integer | Self::Decimal => None,
            Self::String | Self::Password => Some(format!(
                "\"{}\"",
                value
                    .replace('\\', "\\\\")
                    .replace('"', "\\\"")
                    .replace('$', "\\$")
                    .replace('\n', "\\n")
                    .replace('\r', "\\r")
                    .replace('\t', "\\t")
            )),
        }
    }
}

impl std::fmt::Display for Kind {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::String => "String",
            Self::Boolean => "Boolean",
            Self::Integer => "Integer",
            Self::Decimal => "Decimal",
            Self::Password => "Password",
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Variable {
    key: String,
    kind: Kind,
    value: String,
    commented: bool,
}

enum Undo {
    Add,
    Edit(usize, DraftRow, bool),
    TogglePassword(usize),
}

#[derive(Clone, PartialEq, Eq)]
enum DraftRow {
    Variable(Variable),
    Note(String),
}

impl DraftRow {
    fn variable(&self) -> Option<&Variable> {
        match self {
            Self::Variable(variable) => Some(variable),
            Self::Note(_) => None,
        }
    }
}

struct Assignment {
    original: Variable,
    prefix: String,
    separator: String,
    raw_value: String,
    suffix: String,
    ending: String,
    raw: String,
    commented_raw: Option<String>,
}

enum Part {
    Raw(String),
    Assignment(usize, Box<Assignment>),
    Note(usize, String),
    Inserted(usize),
}

impl Part {
    fn row_index(&self) -> Option<usize> {
        match self {
            Self::Raw(_) => None,
            Self::Assignment(index, _) | Self::Note(index, _) | Self::Inserted(index) => {
                Some(*index)
            }
        }
    }
}

pub struct Editor {
    target: PathBuf,
    file_name: String,
    source: String,
    parts: Vec<Part>,
    rows: Vec<Option<DraftRow>>,
    saved_rows: Vec<Option<DraftRow>>,
    undo: Vec<Undo>,
    visible_passwords: HashSet<usize>,
    confirm_discard: bool,
    search: String,
    open_insert_menu: Option<InsertAnchor>,
    line_ending: &'static str,
    bom: bool,
    status: Option<Result<(), String>>,
}

fn normalize_key(input: &str) -> String {
    input
        .chars()
        .filter_map(|character| match character {
            'a'..='z' => Some(character.to_ascii_uppercase()),
            'A'..='Z' | '_' => Some(character),
            ' ' => Some('_'),
            _ => None,
        })
        .collect()
}

fn quoted_value(input: &str, quote: char) -> Option<(usize, String)> {
    let mut value = String::new();
    let mut characters = input.char_indices().skip(1);
    while let Some((index, character)) = characters.next() {
        if character == quote {
            return Some((index + 1, value));
        }
        if character == '\\' && quote == '"' {
            let (_, escaped) = characters.next()?;
            match escaped {
                'n' => value.push('\n'),
                'r' => value.push('\r'),
                't' => value.push('\t'),
                '\\' | '"' | '$' => value.push(escaped),
                _ => {
                    value.push('\\');
                    value.push(escaped);
                }
            }
        } else {
            value.push(character);
        }
    }
    None
}

fn assignment_key(first_line: &str) -> Option<(&str, usize, usize)> {
    let trimmed = first_line.trim_start_matches([' ', '\t']);
    let body = trimmed
        .strip_prefix("export")
        .filter(|rest| rest.starts_with([' ', '\t']))
        .map_or(trimmed, |rest| rest.trim_start_matches([' ', '\t']));
    let (left, _) = body.split_once('=')?;
    let key = left.trim_end_matches([' ', '\t']);
    if key.is_empty()
        || !key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        return None;
    }

    let key_start = first_line.len() - body.len();
    Some((key, key_start, key_start + left.len() + 1))
}

fn parse_assignment(input: &str) -> Option<Assignment> {
    let (key, key_start, after_equals) = assignment_key(input.split('\n').next()?)?;
    let after_equals = &input[after_equals..];
    let value_input = after_equals.trim_start_matches([' ', '\t']);
    let value_start = input.len() - value_input.len();
    let quote = value_input
        .chars()
        .next()
        .filter(|c| matches!(c, '\'' | '"'));
    let (value_length, value) = if let Some(quote) = quote {
        quoted_value(value_input, quote)?
    } else {
        let line = value_input.split(['\r', '\n']).next()?;
        let comment = line.char_indices().find(|&(index, character)| {
            character == '#' && (index == 0 || line.as_bytes()[index - 1].is_ascii_whitespace())
        });
        let value = line[..comment.map_or(line.len(), |(index, _)| index)].trim_end();
        (value.len(), value.to_owned())
    };

    let value_end = value_start + value_length;
    let raw_end = input[value_end..]
        .find('\n')
        .map_or(input.len(), |index| value_end + index + 1);
    let raw = &input[..raw_end];
    let suffix = raw[value_end..].trim_end_matches(['\n', '\r']);
    if !suffix.trim_start().is_empty() && !suffix.trim_start().starts_with('#') {
        return None;
    }
    let (suffix, explicit_kind) = suffix
        .rsplit_once(" # environmentx:type=")
        .or_else(|| {
            suffix
                .strip_prefix("# environmentx:type=")
                .map(|kind| ("", kind))
        })
        .and_then(|(suffix, label)| {
            Kind::ALL
                .into_iter()
                .find(|kind| kind.to_string() == label)
                .map(|kind| (suffix, kind))
        })
        .map_or((suffix, None), |(suffix, kind)| (suffix, Some(kind)));
    let ending = &raw[raw.trim_end_matches(['\n', '\r']).len()..];

    Some(Assignment {
        original: Variable {
            key: key.to_owned(),
            kind: explicit_kind.unwrap_or_else(|| Kind::infer(key, &value, quote.is_some())),
            value,
            commented: false,
        },
        prefix: input[..key_start].to_owned(),
        separator: input[key_start + key.len()..value_start].to_owned(),
        raw_value: input[value_start..value_end].to_owned(),
        suffix: suffix.to_owned(),
        ending: ending.to_owned(),
        raw: raw.to_owned(),
        commented_raw: None,
    })
}

fn comment_parts(line: &str) -> Option<(&str, &str)> {
    let trimmed = line.trim_start_matches([' ', '\t']);
    let body = trimmed.strip_prefix('#')?;
    let indent = &line[..line.len() - trimmed.len()];
    Some((indent, body.strip_prefix(' ').unwrap_or(body)))
}

fn parse_commented_assignment(input: &str) -> Option<Assignment> {
    let mut lines = input.split_inclusive('\n');
    let first_line = lines.next()?;
    let (indent, body) = comment_parts(first_line)?;
    let (_, _, after_equals) = assignment_key(body)?;

    let mut uncommented = format!("{indent}{body}");
    let mut assignment = if let Some(assignment) = parse_assignment(&uncommented) {
        assignment
    } else {
        let value = body[after_equals..].trim_start_matches([' ', '\t']);
        let quote = value.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
        if quoted_value(value, quote).is_some() {
            return None;
        }
        for line in lines {
            let Some((indent, body)) = comment_parts(line) else {
                break;
            };
            uncommented.push_str(indent);
            uncommented.push_str(body);
        }
        parse_assignment(&uncommented)?
    };

    let line_count = assignment.raw.split_inclusive('\n').count();
    let original_len = input
        .split_inclusive('\n')
        .take(line_count)
        .map(str::len)
        .sum::<usize>();
    assignment.original.commented = true;
    assignment.commented_raw = Some(input[..original_len].to_owned());
    Some(assignment)
}

fn write_assignment(output: &mut String, assignment: &str, commented: bool) {
    if commented {
        for line in assignment.split_inclusive('\n') {
            output.push_str("# ");
            output.push_str(line);
        }
    } else {
        output.push_str(assignment);
    }
}

fn write_note(output: &mut String, note: &str, ending: &str) {
    output.push('#');
    if !note.is_empty() {
        output.push(' ');
        output.push_str(note);
    }
    output.push_str(ending);
}

impl Editor {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file_name = path
            .file_name()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Missing file name"))?
            .to_string_lossy()
            .into_owned();
        let target = fs::canonicalize(path)?;
        let source = fs::read_to_string(&target)?;
        let mut editor = Self {
            target,
            file_name,
            source,
            parts: Vec::new(),
            rows: Vec::new(),
            saved_rows: Vec::new(),
            undo: Vec::new(),
            visible_passwords: HashSet::new(),
            confirm_discard: false,
            search: String::new(),
            open_insert_menu: None,
            line_ending: "\n",
            bom: false,
            status: None,
        };
        editor.reload_parts();
        editor.saved_rows.clone_from(&editor.rows);
        Ok(editor)
    }

    fn reload_parts(&mut self) {
        self.parts.clear();
        self.rows.clear();
        self.line_ending = if self.source.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        self.bom = self.source.starts_with('\u{feff}');
        let mut remaining = self.source.strip_prefix('\u{feff}').unwrap_or(&self.source);

        while !remaining.is_empty() {
            if let Some(assignment) =
                parse_assignment(remaining).or_else(|| parse_commented_assignment(remaining))
            {
                let original = assignment.commented_raw.as_ref().unwrap_or(&assignment.raw);
                remaining = &remaining[original.len()..];
                let index = self.rows.len();
                self.rows
                    .push(Some(DraftRow::Variable(assignment.original.clone())));
                self.parts
                    .push(Part::Assignment(index, Box::new(assignment)));
            } else {
                let end = remaining
                    .find('\n')
                    .map_or(remaining.len(), |index| index + 1);
                let raw = &remaining[..end];
                if let Some((_, note)) = comment_parts(raw.trim_end_matches(['\r', '\n'])) {
                    self.parts.push(Part::Note(self.rows.len(), raw.to_owned()));
                    self.rows.push(Some(DraftRow::Note(note.to_owned())));
                } else {
                    self.parts.push(Part::Raw(raw.to_owned()));
                }
                remaining = &remaining[end..];
            }
        }
    }

    fn render(&self) -> Result<String, String> {
        let mut output = String::new();
        if self.bom {
            output.push('\u{feff}');
        }

        for part in &self.parts {
            match part {
                Part::Raw(raw) => output.push_str(raw),
                Part::Note(index, raw) => {
                    if let Some(DraftRow::Note(note)) = self.row(*index) {
                        let body = raw.trim_end_matches(['\r', '\n']);
                        let (indent, original) = comment_parts(body).expect("note starts with #");
                        if note == original {
                            output.push_str(raw);
                        } else {
                            output.push_str(indent);
                            write_note(&mut output, note, &raw[body.len()..]);
                        }
                    }
                }
                Part::Assignment(index, assignment) => {
                    let Some(variable) = self.row(*index).and_then(DraftRow::variable) else {
                        continue;
                    };
                    if variable.key != assignment.original.key
                        || (assignment.original.commented && !variable.commented)
                    {
                        self.validate_new_key(variable)?;
                    }

                    let same_value = variable.value == assignment.original.value
                        && variable.kind == assignment.original.kind;
                    if variable.key == assignment.original.key && same_value {
                        if let Some(original) = assignment
                            .commented_raw
                            .as_ref()
                            .filter(|_| variable.commented)
                        {
                            output.push_str(original);
                        } else {
                            write_assignment(&mut output, &assignment.raw, variable.commented);
                        }
                        continue;
                    }

                    let encoded;
                    let value = if same_value {
                        &assignment.raw_value
                    } else {
                        encoded = encode(variable)?;
                        &encoded
                    };
                    let mut line = format!(
                        "{}{}{}{value}",
                        assignment.prefix, variable.key, assignment.separator
                    );
                    if assignment.suffix.starts_with('#') {
                        line.push(' ');
                    }
                    line.push_str(&assignment.suffix);
                    append_kind(&mut line, variable, value);
                    line.push_str(&assignment.ending);
                    write_assignment(&mut output, &line, variable.commented);
                }
                Part::Inserted(index) => {
                    if let Some(row) = self.row(*index) {
                        self.write_inserted_row(&mut output, row)?;
                    }
                }
            }
        }
        Ok(output)
    }

    fn write_inserted_row(&self, output: &mut String, row: &DraftRow) -> Result<(), String> {
        if !output.is_empty() && output != "\u{feff}" && !output.ends_with('\n') {
            output.push_str(self.line_ending);
        }
        match row {
            DraftRow::Variable(variable) => {
                self.validate_new_key(variable)?;
                let value = encode(variable)?;
                let mut line = format!("{}={value}", variable.key);
                append_kind(&mut line, variable, &value);
                line.push_str(self.line_ending);
                write_assignment(output, &line, variable.commented);
            }
            DraftRow::Note(note) => write_note(output, note, self.line_ending),
        }
        Ok(())
    }

    fn validate_new_key(&self, variable: &Variable) -> Result<(), String> {
        let key = &variable.key;
        if key.is_empty() {
            return Err("Every variable needs a key.".into());
        }
        if !variable.commented
            && self
                .rows
                .iter()
                .flatten()
                .filter_map(DraftRow::variable)
                .filter(|other| !other.commented && &other.key == key)
                .nth(1)
                .is_some()
        {
            return Err(format!("The key {key} is already in use."));
        }
        Ok(())
    }

    fn save(&mut self) -> Result<(), String> {
        let output = self.render()?;
        let save = || -> io::Result<()> {
            let directory = self
                .target
                .parent()
                .ok_or_else(|| io::Error::other("Missing parent directory"))?;
            let mut temp = tempfile::NamedTempFile::new_in(directory)?;
            temp.write_all(output.as_bytes())?;
            temp.as_file()
                .set_permissions(fs::metadata(&self.target)?.permissions())?;
            temp.as_file().sync_all()?;
            if fs::read_to_string(&self.target)? != self.source {
                return Err(io::Error::other(
                    "The file changed on disk. Reopen the editor to load the latest version.",
                ));
            }
            temp.persist(&self.target)?;
            Ok(())
        };
        if output != self.source {
            save().map_err(|error| format!("Could not save {}: {error}", self.file_name))?;
            self.source = output;
        }
        self.saved_rows.clone_from(&self.rows);
        Ok(())
    }

    fn toggle_password(&mut self, index: usize) {
        if !self.visible_passwords.remove(&index) {
            self.visible_passwords.insert(index);
        }
    }

    fn row(&self, index: usize) -> Option<&DraftRow> {
        self.rows.get(index).and_then(Option::as_ref)
    }

    fn has_unsaved_changes(&self) -> bool {
        let last = self.rows.len().max(self.saved_rows.len());
        (0..last)
            .any(|index| self.row(index) != self.saved_rows.get(index).and_then(Option::as_ref))
    }

    fn edit(&mut self, index: usize, change: impl FnOnce(&mut Variable)) {
        let Some(DraftRow::Variable(variable)) = self.rows.get_mut(index).and_then(Option::as_mut)
        else {
            return;
        };
        let previous = variable.clone();
        change(variable);
        if *variable != previous {
            let was_visible = self.visible_passwords.contains(&index);
            if variable.kind != previous.kind {
                self.visible_passwords.remove(&index);
            }
            self.undo
                .push(Undo::Edit(index, DraftRow::Variable(previous), was_visible));
        }
    }

    fn insert_row(&mut self, anchor: Option<usize>, choice: InsertRow) {
        let position = if let Some(anchor) = anchor {
            let Some(position) = self
                .parts
                .iter()
                .position(|part| part.row_index() == Some(anchor))
            else {
                return;
            };
            position + usize::from(choice.is_below())
        } else {
            self.parts.len()
        };

        self.search.clear();
        self.open_insert_menu = None;
        self.parts.insert(position, Part::Inserted(self.rows.len()));
        self.rows.push(Some(choice.new_row()));
        self.undo.push(Undo::Add);
    }

    pub fn update(&mut self, message: Message) -> bool {
        if self.confirm_discard {
            match message {
                Message::Discard => return true,
                Message::Stay => self.confirm_discard = false,
                _ => {}
            }
            return false;
        }

        self.status = None;
        match message {
            Message::Back => {
                if !self.has_unsaved_changes() {
                    return true;
                }
                self.confirm_discard = true;
            }
            Message::Stay | Message::Discard => {}
            Message::Undo => match self.undo.pop() {
                Some(Undo::Add) => {
                    self.open_insert_menu = None;
                    self.rows.pop();
                    let index = self.rows.len();
                    self.parts.retain(|part| part.row_index() != Some(index));
                    self.visible_passwords.remove(&index);
                }
                Some(Undo::Edit(index, row, was_visible)) => {
                    self.rows[index] = Some(row);
                    if was_visible {
                        self.visible_passwords.insert(index);
                    } else {
                        self.visible_passwords.remove(&index);
                    }
                }
                Some(Undo::TogglePassword(index)) => self.toggle_password(index),
                None => {}
            },
            Message::Insert(anchor, choice) => self.insert_row(anchor, choice),
            Message::ToggleInsertMenu(anchor) => {
                self.open_insert_menu = (self.open_insert_menu != Some(anchor)).then_some(anchor);
            }
            Message::EditNote(index, mut note) => {
                note.retain(|character| !matches!(character, '\r' | '\n'));
                if let Some(DraftRow::Note(previous)) =
                    self.rows.get_mut(index).and_then(Option::as_mut)
                    && *previous != note
                {
                    let previous = std::mem::replace(previous, note);
                    self.undo
                        .push(Undo::Edit(index, DraftRow::Note(previous), false));
                }
            }
            Message::Delete(index) => {
                if let Some(row) = self.rows.get_mut(index).and_then(Option::take) {
                    self.open_insert_menu = None;
                    let was_visible = self.visible_passwords.remove(&index);
                    self.undo.push(Undo::Edit(index, row, was_visible));
                }
            }
            Message::Search(search) => {
                self.search = search;
                self.open_insert_menu = None;
            }
            Message::Key(index, key) => {
                self.edit(index, |variable| variable.key = normalize_key(&key))
            }
            Message::Kind(index, kind) => {
                self.edit(index, |variable| {
                    if variable.kind != kind {
                        variable.kind = kind;
                        variable.value.clear();
                        if kind == Kind::Boolean {
                            variable.value.push_str("false");
                        }
                    }
                });
            }
            Message::Value(index, mut value) => self.edit(index, |variable| {
                if variable.kind == Kind::Decimal {
                    value.retain(|character| character.is_ascii_digit() || character == '.');
                }
                variable.value = value;
            }),
            Message::Comment(index, commented) => {
                self.edit(index, |variable| variable.commented = commented);
            }
            Message::TogglePassword(index) => {
                self.toggle_password(index);
                self.undo.push(Undo::TogglePassword(index));
            }
            Message::Save => self.status = Some(self.save()),
        }
        false
    }

    fn insert_button(&self, anchor: InsertAnchor) -> Element<'_, Message> {
        button(if self.open_insert_menu == Some(anchor) {
            "−"
        } else {
            "+"
        })
        .style(button::secondary)
        .width(36)
        .on_press(Message::ToggleInsertMenu(anchor))
        .into()
    }

    fn insert_menu(&self, anchor: InsertAnchor) -> Option<Element<'_, Message>> {
        if self.open_insert_menu != Some(anchor) {
            return None;
        }
        let mut menu = column![].spacing(4);
        if let InsertAnchor::Row(index) = anchor {
            for choice in InsertRow::OPTIONS {
                menu = menu.push(
                    button(text(choice.to_string()))
                        .style(button::secondary)
                        .width(Fill)
                        .on_press(Message::Insert(Some(index), choice)),
                );
            }
        } else {
            for (label, choice) in [
                ("Add variable", InsertRow::VariableBelow),
                ("Add comentario", InsertRow::NoteBelow),
            ] {
                menu = menu.push(
                    button(label)
                        .style(button::secondary)
                        .width(Fill)
                        .on_press(Message::Insert(None, choice)),
                );
            }
        }
        Some(
            container(menu)
                .padding(6)
                .width(210)
                .style(crate::theme::panel)
                .into(),
        )
    }

    pub fn view(&self) -> Element<'_, Message> {
        if self.confirm_discard {
            return iced::widget::center(
                container(
                    column![
                        text("Unsaved changes").size(26),
                        text("Discard your changes and leave the editor?"),
                        row![
                            button("Keep editing").on_press(Message::Stay),
                            button("Discard changes")
                                .style(button::secondary)
                                .on_press(Message::Discard),
                        ]
                        .spacing(12),
                    ]
                    .spacing(16),
                )
                .padding(24)
                .style(crate::theme::panel),
            )
            .into();
        }

        let mut fields = column![
            row![
                iced::widget::space().width(36),
                text("Comment").width(80),
                text("Key").width(Fill),
                text("Type").width(116),
                text("Value").width(Fill),
                iced::widget::space().width(70),
            ]
            .spacing(12)
        ]
        .spacing(10);

        let query = self.search.trim().to_ascii_uppercase();
        let mut matches = self
            .parts
            .iter()
            .filter_map(Part::row_index)
            .filter_map(|index| self.row(index).map(|row| (index, row)))
            .filter(|(_, row)| match row {
                DraftRow::Variable(variable) => variable.key.to_ascii_uppercase().contains(&query),
                DraftRow::Note(_) => query.is_empty(),
            })
            .peekable();
        let mut rows = iced::widget::keyed::Column::new().spacing(10);
        if matches.peek().is_none() {
            if query.is_empty() {
                fields = fields
                    .push(
                        row![
                            self.insert_button(InsertAnchor::Empty),
                            text("No variables or comments yet.").size(14),
                        ]
                        .spacing(12)
                        .align_y(iced::Alignment::Center),
                    )
                    .extend(self.insert_menu(InsertAnchor::Empty));
            } else {
                fields = fields.push(text("No matching keys.").size(14));
            }
        }
        for (index, draft) in matches {
            let anchor = InsertAnchor::Row(index);
            let insert = self.insert_button(anchor);
            let delete = button("Delete")
                .style(button::secondary)
                .width(70)
                .on_press(Message::Delete(index));
            let variable = match draft {
                DraftRow::Variable(variable) => variable,
                DraftRow::Note(note) => {
                    rows = rows.push(
                        index,
                        column![
                            row![
                                insert,
                                text("#").width(80),
                                text_input("Comment", note)
                                    .width(Fill)
                                    .on_input(move |note| Message::EditNote(index, note)),
                                delete,
                            ]
                            .align_y(iced::Alignment::Center)
                            .spacing(12)
                        ]
                        .spacing(6)
                        .extend(self.insert_menu(anchor)),
                    );
                    continue;
                }
            };
            let value: Element<'_, _> = if variable.kind == Kind::Boolean {
                toggler(variable.value.eq_ignore_ascii_case("true"))
                    .label(if variable.value.eq_ignore_ascii_case("true") {
                        "True"
                    } else {
                        "False"
                    })
                    .on_toggle(move |value| Message::Value(index, value.to_string()))
                    .into()
            } else {
                let placeholder = match variable.kind {
                    Kind::Integer => "Integer value",
                    Kind::Decimal => "Decimal value",
                    Kind::Password => "Password",
                    _ => "Value",
                };
                let password = variable.kind == Kind::Password;
                let visible = self.visible_passwords.contains(&index);
                let input = text_input(placeholder, &variable.value)
                    .secure(password && !visible)
                    .on_input(move |value| Message::Value(index, value))
                    .width(Fill);
                if password {
                    row![
                        input,
                        button(if visible { "Hide" } else { "Show" })
                            .style(button::secondary)
                            .on_press(Message::TogglePassword(index)),
                    ]
                    .spacing(8)
                    .align_y(iced::Alignment::Center)
                    .into()
                } else {
                    input.into()
                }
            };

            rows = rows.push(
                index,
                column![
                    row![
                        insert,
                        toggler(variable.commented)
                            .on_toggle(move |commented| Message::Comment(index, commented))
                            .width(80),
                        text_input("VARIABLE_NAME", &variable.key)
                            .on_input(move |key| Message::Key(index, key))
                            .width(Fill),
                        pick_list(Kind::ALL, Some(variable.kind), move |kind| Message::Kind(
                            index, kind
                        ))
                        .width(116),
                        container(value).width(Fill),
                        delete,
                    ]
                    .align_y(iced::Alignment::Center)
                    .spacing(12)
                ]
                .spacing(6)
                .extend(self.insert_menu(anchor)),
            );
        }
        fields = fields.push(rows);

        let mut content = column![
            row![
                button("Back")
                    .style(button::secondary)
                    .on_press(Message::Back),
                column![
                    text("Edit environment").size(28),
                    text(&self.file_name).size(14)
                ]
                .spacing(4)
                .width(Fill),
                button("Save").padding([8, 18]).on_press(Message::Save),
            ]
            .spacing(16)
            .align_y(iced::Alignment::Center),
            text_input("Search by key", &self.search).on_input(Message::Search),
            container(scrollable(fields).height(Fill))
                .padding(16)
                .height(Fill)
                .style(crate::theme::panel),
        ]
        .spacing(16);
        if let Some(status) = &self.status {
            content = content.push(match status {
                Ok(()) => text(format!("Saved to {}", self.file_name)).style(text::success),
                Err(error) => text(error).style(text::danger),
            });
        }

        container(content)
            .width(Fill)
            .height(Fill)
            .padding(28)
            .into()
    }
}

fn encode(variable: &Variable) -> Result<String, String> {
    variable
        .kind
        .encode(&variable.value)
        .ok_or_else(|| format!("Enter a valid {} for {}.", variable.kind, variable.key))
}

fn append_kind(output: &mut String, variable: &Variable, value: &str) {
    let quoted = value.starts_with(['"', '\'']);
    if Kind::infer(&variable.key, &variable.value, quoted) != variable.kind {
        output.push_str(" # environmentx:type=");
        output.push_str(&variable.kind.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn variable(editor: &Editor, index: usize) -> &Variable {
        editor.row(index).and_then(DraftRow::variable).unwrap()
    }

    #[test]
    fn edits_and_deletes_notes_and_variables_with_undo() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join(".env");
        let original = "  #Existing note\r\nPORT=8080\r\n\r\n#HOST=localhost";
        fs::write(&path, original)?;
        let mut editor = Editor::open(&path)?;
        editor.update(Message::Delete(0));
        editor.update(Message::Delete(1));
        assert_eq!(fs::read_to_string(&path)?, original);
        editor.save().unwrap();
        assert_eq!(fs::read_to_string(&path)?, "\r\n#HOST=localhost");

        editor.update(Message::Undo);
        editor.update(Message::Undo);
        assert_eq!(editor.render().unwrap(), original);
        editor.update(Message::EditNote(0, "Updated note".into()));
        editor.update(Message::Insert(None, InsertRow::NoteBelow));
        editor.update(Message::EditNote(3, "New note".into()));
        editor.save().unwrap();
        assert_eq!(
            fs::read_to_string(&path)?,
            "  # Updated note\r\nPORT=8080\r\n\r\n#HOST=localhost\r\n# New note\r\n"
        );
        Ok(())
    }

    #[test]
    fn normalizes_edited_keys() {
        assert_eq!(normalize_key("my api-key_2! á"), "MY_APIKEY__");
    }

    #[test]
    fn inserts_above_and_below_in_file_order_and_supports_undo() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join(".env");
        fs::write(&path, "FIRST=one\r\n\r\n# Second\r\nLAST=three")?;
        let mut editor = Editor::open(&path)?;
        editor.update(Message::Insert(Some(1), InsertRow::VariableAbove));
        editor.update(Message::Key(3, "before note".into()));
        editor.update(Message::Insert(Some(1), InsertRow::VariableBelow));
        editor.update(Message::Key(4, "after note".into()));
        editor.update(Message::Insert(Some(0), InsertRow::NoteAbove));
        editor.update(Message::EditNote(5, "Above first".into()));
        editor.update(Message::Insert(Some(2), InsertRow::NoteBelow));
        editor.update(Message::EditNote(6, "Below last".into()));

        editor.save().unwrap();
        assert_eq!(
            fs::read_to_string(&path)?,
            concat!(
                "# Above first\r\n",
                "FIRST=one\r\n\r\n",
                "BEFORE_NOTE=\"\"\r\n",
                "# Second\r\n",
                "AFTER_NOTE=\"\"\r\n",
                "LAST=three\r\n",
                "# Below last\r\n",
            ),
        );
        editor.update(Message::Undo);
        editor.update(Message::Undo);
        assert!(editor.render().unwrap().ends_with("LAST=three"));
        Ok(())
    }

    #[test]
    fn reads_and_toggles_commented_assignments() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join(".env");
        let original = concat!(
            "# Environment settings\r\n",
            "#PORT=8080 # local port\r\n",
            "NOTE='first\r\nsecond'\r\n",
            "DEBUG=false\r\n",
        );
        fs::write(&path, original)?;
        let mut editor = Editor::open(&path)?;
        assert_eq!(editor.rows.len(), 4);
        assert_eq!(variable(&editor, 1).key, "PORT");
        assert_eq!(variable(&editor, 1).kind, Kind::Integer);
        assert!(variable(&editor, 1).commented);
        assert!(!variable(&editor, 2).commented);
        assert_eq!(editor.render().unwrap(), original);

        editor.update(Message::Comment(1, false));
        editor.update(Message::Comment(2, true));
        editor.save().unwrap();
        assert_eq!(
            fs::read_to_string(&path)?,
            concat!(
                "# Environment settings\r\n",
                "PORT=8080 # local port\r\n",
                "# NOTE='first\r\n",
                "# second'\r\n",
                "DEBUG=false\r\n",
            ),
        );

        let mut reopened = Editor::open(&path)?;
        assert_eq!(variable(&reopened, 2).value, "first\r\nsecond");
        assert!(variable(&reopened, 2).commented);
        reopened.update(Message::Comment(2, false));
        assert!(!variable(&reopened, 2).commented);
        reopened.update(Message::Undo);
        assert!(variable(&reopened, 2).commented);
        Ok(())
    }

    #[test]
    fn undo_restores_values_visibility_and_clean_back_navigation() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join(".env");
        fs::write(&path, "PASSWORD=example\n")?;
        let mut editor = Editor::open(&path)?;

        editor.update(Message::TogglePassword(0));
        assert!(editor.visible_passwords.contains(&0));
        editor.update(Message::Kind(0, Kind::Boolean));
        assert_eq!(variable(&editor, 0).value, "false");
        assert!(!editor.visible_passwords.contains(&0));
        editor.update(Message::Undo);
        assert_eq!(variable(&editor, 0).value, "example");
        assert!(editor.visible_passwords.contains(&0));
        editor.update(Message::Kind(0, Kind::Decimal));
        assert!(variable(&editor, 0).value.is_empty());
        assert!(!editor.visible_passwords.contains(&0));
        editor.update(Message::Value(0, "a-4.5.6e".into()));
        assert_eq!(variable(&editor, 0).value, "4.5.6");
        assert!(editor.save().is_err());
        assert!(!editor.update(Message::Back));
        assert!(editor.confirm_discard);
        editor.update(Message::Stay);
        editor.update(Message::Undo);
        editor.update(Message::Undo);
        assert_eq!(variable(&editor, 0).value, "example");
        assert!(editor.visible_passwords.contains(&0));
        editor.update(Message::Undo);
        assert!(!editor.visible_passwords.contains(&0));
        assert!(editor.update(Message::Back));
        Ok(())
    }

    #[test]
    fn undo_after_save_changes_the_draft_until_saved_again() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join(".env");
        fs::write(&path, "")?;
        let mut editor = Editor::open(&path)?;
        editor.update(Message::Insert(None, InsertRow::VariableBelow));
        editor.update(Message::Key(0, "name".into()));
        editor.save().unwrap();

        editor.update(Message::Undo);
        editor.update(Message::Undo);
        assert!(editor.rows.is_empty());
        assert!(fs::read_to_string(&path)?.starts_with("NAME="));
        assert!(!editor.update(Message::Back));
        editor.update(Message::Stay);
        editor.save().unwrap();
        assert!(fs::read_to_string(&path)?.is_empty());
        assert!(editor.update(Message::Back));
        Ok(())
    }

    #[test]
    fn editing_preserves_other_assignments_and_comments() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join(".env");
        let original = concat!(
            "# Config\r\n",
            "export enabled = TRUE # feature flag\r\n",
            "COUNT=12\r\n",
            "RATE=1.25\r\n",
            "NAME='123'\r\n",
            "PASSWORD=\"first\r\nsecond=part\"\r\n",
            "URL=https://example.test/${NAME}\r\n",
        );
        fs::write(&path, original)?;
        let mut editor = Editor::open(&path)?;
        assert_eq!(
            editor
                .rows
                .iter()
                .flatten()
                .filter_map(DraftRow::variable)
                .map(|var| var.kind)
                .collect::<Vec<_>>(),
            [
                Kind::Boolean,
                Kind::Integer,
                Kind::Decimal,
                Kind::String,
                Kind::Password,
                Kind::String,
            ]
        );
        assert_eq!(editor.render().unwrap(), original);
        editor.update(Message::Key(1, "feature enabled".into()));
        editor.update(Message::Value(1, "false".into()));
        editor.save().unwrap();
        assert_eq!(
            fs::read_to_string(&path)?,
            original.replace("enabled = TRUE", "FEATURE_ENABLED = false")
        );
        Ok(())
    }

    #[test]
    fn saves_explicit_types_and_detects_external_edits() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join(".env");
        fs::write(&path, "")?;
        let mut editor = Editor::open(&path)?;
        editor.update(Message::Insert(None, InsertRow::VariableBelow));
        editor.update(Message::Key(0, "credential".into()));
        editor.update(Message::Kind(0, Kind::Password));
        let password = "some \"quoted\" \\ value with $";
        editor.update(Message::Value(0, password.into()));
        editor.save().unwrap();

        let mut editor = Editor::open(&path)?;
        assert_eq!(variable(&editor, 0).kind, Kind::Password);
        assert_eq!(variable(&editor, 0).value, password);
        editor.update(Message::Value(0, "changed".into()));
        fs::write(&path, "SESSION=updated\n")?;
        assert!(editor.save().is_err());
        assert_eq!(fs::read_to_string(&path)?, "SESSION=updated\n");
        Ok(())
    }
}
