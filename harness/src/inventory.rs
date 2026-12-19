//! Reference inventory extraction: CLI help, format list, dynamic symbols and
//! Clang AST record/enum declarations merged with record layouts.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Provenance embedded at the top of every generated inventory file.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Provenance {
    pub reference_version: String,
    pub commit_sha: String,
    pub configs: Vec<String>,
    pub command: String,
    /// Pinned OCI image reference (`repo@sha256:...`) used to produce the
    /// output, when the generator ran the reference container.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_digest: Option<String>,
}

/// One entry of `magick -list format`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct FormatEntry {
    pub name: String,
    pub module: String,
    pub mode: String,
    pub description: String,
}

/// One CLI help entry (`magick -help`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct CommandEntry {
    pub name: String,
    pub summary: String,
}

/// One CLI option with its argument syntax.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct OptionEntry {
    pub name: String,
    pub arguments: Vec<String>,
    pub summary: String,
}

/// A field of a C record (struct or union).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct AstField {
    pub c_type: String,
    pub name: String,
    pub offset: Option<u64>,
}

/// A record or enum declaration extracted from the Clang JSON AST.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum AstDecl {
    Record {
        name: String,
        kind: String,
        fields: Vec<AstField>,
        size: Option<u64>,
        align: Option<u64>,
    },
    Enum {
        name: String,
        constants: Vec<(String, String)>,
    },
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct StructField {
    pub name: String,
    pub c_type: String,
    pub offset: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct StructEntry {
    pub name: String,
    pub kind: String,
    pub size: u64,
    pub align: u64,
    pub fields: Vec<StructField>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct EnumConstant {
    pub name: String,
    pub value: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct EnumEntry {
    pub name: String,
    pub constants: Vec<EnumConstant>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct CommandsFile {
    pub provenance: Provenance,
    pub commands: Vec<CommandEntry>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct OptionsFile {
    pub provenance: Provenance,
    pub options: Vec<OptionEntry>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct FormatsFile {
    pub provenance: Provenance,
    pub formats: Vec<FormatEntry>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct SymbolsFile {
    pub provenance: Provenance,
    pub symbols: Vec<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct StructsFile {
    pub provenance: Provenance,
    pub structs: Vec<StructEntry>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct EnumsFile {
    pub provenance: Provenance,
    pub enums: Vec<EnumEntry>,
}

/// Counts produced by [`build_inventory`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InventoryStats {
    pub commands: usize,
    pub options: usize,
    pub formats: usize,
    pub symbols: usize,
    pub structs: usize,
    pub enums: usize,
}

/// Return the C translation unit used to dump the reference AST.
pub fn probe_source(headers: &[&str]) -> String {
    let mut out = String::new();
    for header in headers {
        let header = header.trim();
        if header.starts_with("#include") || header.starts_with('<') {
            out.push_str(header);
        } else {
            out.push_str("#include <");
            out.push_str(header);
            out.push('>');
        }
        out.push('\n');
    }
    out.push_str("\nint main(void) {\n  return 0;\n}\n");
    out
}

/// Emit a C file with `sizeof` expressions for every record in the AST so
/// Clang computes and dumps their layouts.
pub fn layout_probe_source(decls: &[AstDecl]) -> String {
    let mut out = String::from(
        "#include <MagickCore/MagickCore.h>\n#include <MagickWand/MagickWand.h>\n\nint main(void) {\n  unsigned long long total = 0;\n",
    );
    for decl in decls {
        if let AstDecl::Record { name, kind, .. } = decl {
            out.push_str(&format!("  total += sizeof({kind} {name});\n"));
        }
    }
    out.push_str("  return (int)(total == 0);\n}\n");
    out
}

fn is_format_mode(token: &str) -> bool {
    token.len() == 3 && token.chars().all(|c| matches!(c, 'r' | 'w' | '+' | '-'))
}

/// Parse the fixed-column output of `magick -list format`.
pub fn parse_formats_list(text: &str) -> Vec<FormatEntry> {
    let mut entries = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("Format") || trimmed.starts_with("---") {
            continue;
        }
        // Token spans (UTF-8 safe: char_indices yields byte offsets).
        let mut tokens: Vec<(usize, usize)> = Vec::new();
        let mut in_token = false;
        let mut start = 0usize;
        for (idx, ch) in line.char_indices() {
            if ch.is_whitespace() {
                if in_token {
                    tokens.push((start, idx));
                    in_token = false;
                }
            } else if !in_token {
                start = idx;
                in_token = true;
            }
        }
        if in_token {
            tokens.push((start, line.len()));
        }
        if tokens.len() < 2 {
            continue;
        }
        let token = |i: usize| &line[tokens[i].0..tokens[i].1];
        let Some(mode_idx) = (1..tokens.len()).find(|&i| is_format_mode(token(i))) else {
            continue;
        };
        if mode_idx > 2 {
            continue;
        }
        let name = token(0).to_string();
        let module = if mode_idx == 2 {
            token(1).to_string()
        } else {
            String::new()
        };
        let mode = token(mode_idx).to_string();
        let description = line[tokens[mode_idx].1..].trim().to_string();
        entries.push(FormatEntry {
            name,
            module,
            mode,
            description,
        });
    }
    entries
}

/// Parse `nm -D --defined-only` output, keeping only defined symbols, sorted and deduped.
pub fn parse_symbols(nm_output: &str) -> Vec<String> {
    let mut symbols = Vec::new();
    for line in nm_output.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        // Undefined entries have no address, so only two fields ("U name").
        if tokens.len() < 3 {
            continue;
        }
        let symbol_type = tokens[1];
        if matches!(symbol_type, "U" | "u" | "w" | "v") {
            continue;
        }
        if !tokens[0].chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let raw_name = tokens[2..].join(" ");
        // Strip ELF symbol-version suffixes (e.g. `MagickWandGenesis@@VERS_10.0`).
        let name = raw_name
            .split_once('@')
            .map(|(base, _)| base.to_string())
            .unwrap_or(raw_name);
        symbols.push(name);
    }
    symbols.sort();
    symbols.dedup();
    symbols
}

fn parse_help_entries(help_text: &str) -> Vec<OptionEntry> {
    const DESCRIPTION_COLUMN: usize = 23;
    let mut entries: Vec<OptionEntry> = Vec::new();
    let mut current: Option<usize> = None;
    for line in help_text.lines() {
        if line.starts_with("  -") {
            let (prefix, description) = if line.len() > DESCRIPTION_COLUMN
                && line.as_bytes()[DESCRIPTION_COLUMN - 1] == b' '
            {
                (
                    &line[..DESCRIPTION_COLUMN],
                    line[DESCRIPTION_COLUMN..].trim().to_string(),
                )
            } else {
                (line, String::new())
            };
            let mut tokens = prefix.split_whitespace();
            let Some(name) = tokens.next() else {
                current = None;
                continue;
            };
            let arguments: Vec<String> = tokens.map(str::to_string).collect();
            entries.push(OptionEntry {
                name: name.to_string(),
                arguments,
                summary: description,
            });
            current = Some(entries.len() - 1);
        } else if line.trim().is_empty() {
            current = None;
        } else if line.starts_with("                       ") {
            if let Some(index) = current {
                let continuation = line.trim();
                if !continuation.is_empty() {
                    if entries[index].summary.is_empty() {
                        entries[index].summary = continuation.to_string();
                    } else {
                        entries[index].summary.push(' ');
                        entries[index].summary.push_str(continuation);
                    }
                }
            }
        } else {
            current = None;
        }
    }
    entries
}

/// Parse `magick -help` into named CLI commands with a one-line summary.
pub fn parse_help_commands(help_text: &str) -> Vec<CommandEntry> {
    parse_help_entries(help_text)
        .into_iter()
        .map(|entry| CommandEntry {
            name: entry.name,
            summary: entry.summary,
        })
        .collect()
}

/// Parse `magick -help` into options with argument syntax and summary.
pub fn parse_help_options(help_text: &str) -> Vec<OptionEntry> {
    parse_help_entries(help_text)
}

fn map_owned_enum_tags(node: &Value, typedef_name: &str, names: &mut HashMap<String, String>) {
    if let Some(array) = node.as_array() {
        for child in array {
            map_owned_enum_tags(child, typedef_name, names);
        }
        return;
    }
    if let Some(owned) = node.get("ownedTagDecl") {
        if owned.get("kind").and_then(Value::as_str) == Some("EnumDecl") {
            if let Some(id) = owned.get("id").and_then(Value::as_str) {
                names
                    .entry(id.to_string())
                    .or_insert_with(|| typedef_name.to_string());
            }
        }
    }
    if let Some(decl) = node.get("decl") {
        if decl.get("kind").and_then(Value::as_str) == Some("EnumDecl") {
            if let Some(id) = decl.get("id").and_then(Value::as_str) {
                names
                    .entry(id.to_string())
                    .or_insert_with(|| typedef_name.to_string());
            }
        }
    }
    if let Some(inner) = node.get("inner").and_then(Value::as_array) {
        for child in inner {
            map_owned_enum_tags(child, typedef_name, names);
        }
    }
}

fn collect_enum_typedef_names(node: &Value, names: &mut HashMap<String, String>) {
    if node.get("kind").and_then(Value::as_str) == Some("TypedefDecl") {
        if let Some(typedef_name) = node.get("name").and_then(Value::as_str) {
            if let Some(inner) = node.get("inner") {
                map_owned_enum_tags(inner, typedef_name, names);
            }
        }
    }
    if let Some(inner) = node.get("inner").and_then(Value::as_array) {
        for child in inner {
            collect_enum_typedef_names(child, names);
        }
    }
}

fn scalar_to_string(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn constant_value_from_expr(node: &Value) -> Option<String> {
    match node.get("kind").and_then(Value::as_str) {
        Some("ConstantExpr") => {
            if let Some(value) = node.get("value").and_then(scalar_to_string) {
                return Some(value);
            }
        }
        Some("InnerConstantExpr") => {
            if let Some(value) = node.get("value").and_then(scalar_to_string) {
                return Some(value);
            }
            if let Some(text) = node.get("text").and_then(Value::as_str) {
                return Some(text.trim().to_string());
            }
        }
        _ => {}
    }
    if let Some(inner) = node.get("inner").and_then(Value::as_array) {
        for child in inner {
            if let Some(value) = constant_value_from_expr(child) {
                return Some(value);
            }
        }
    }
    None
}

fn enum_constant_explicit_value(decl: &Value) -> Option<String> {
    if let Some(inner) = decl.get("inner").and_then(Value::as_array) {
        for child in inner {
            if let Some(value) = constant_value_from_expr(child) {
                return Some(value);
            }
        }
    }
    None
}

fn extract_record(node: &Value, seen: &mut HashSet<String>) -> Option<AstDecl> {
    let name = node.get("name").and_then(Value::as_str)?.trim();
    if name.is_empty() {
        return None;
    }
    let tag = node.get("tagUsed").and_then(Value::as_str)?;
    if tag != "struct" && tag != "union" {
        return None;
    }
    match node.get("completeDefinition").and_then(Value::as_bool) {
        Some(false) => return None,
        Some(true) => {}
        None => {
            // Forward declarations carry no fields. Hand-written AST samples omit
            // the completeDefinition flag, so require at least one direct field.
            let has_field = node
                .get("inner")
                .and_then(Value::as_array)
                .map(|inner| {
                    inner
                        .iter()
                        .any(|child| child.get("kind").and_then(Value::as_str) == Some("FieldDecl"))
                })
                .unwrap_or(false);
            if !has_field {
                return None;
            }
        }
    }
    if !seen.insert(name.to_string()) {
        return None;
    }
    let mut fields = Vec::new();
    if let Some(inner) = node.get("inner").and_then(Value::as_array) {
        for child in inner {
            if child.get("kind").and_then(Value::as_str) != Some("FieldDecl") {
                continue;
            }
            let field_name = child.get("name").and_then(Value::as_str).unwrap_or("");
            if field_name.is_empty() {
                // Anonymous bitfields and anonymous unions have no usable name.
                continue;
            }
            let c_type = child
                .get("type")
                .and_then(|t| t.get("qualType"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            fields.push(AstField {
                c_type,
                name: field_name.to_string(),
                offset: None,
            });
        }
    }
    Some(AstDecl::Record {
        name: name.to_string(),
        kind: tag.to_string(),
        fields,
        size: None,
        align: None,
    })
}

fn extract_enum(node: &Value, enum_names: &HashMap<String, String>) -> Option<AstDecl> {
    let explicit = node
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let name = if !explicit.is_empty() {
        explicit.to_string()
    } else {
        let id = node.get("id").and_then(Value::as_str)?;
        enum_names.get(id)?.clone()
    };
    let mut constants = Vec::new();
    let mut previous: Option<i128> = None;
    if let Some(inner) = node.get("inner").and_then(Value::as_array) {
        for child in inner {
            if child.get("kind").and_then(Value::as_str) != Some("EnumConstantDecl") {
                continue;
            }
            let Some(const_name) = child.get("name").and_then(Value::as_str) else {
                continue;
            };
            if const_name.is_empty() {
                continue;
            }
            let value = match enum_constant_explicit_value(child) {
                Some(raw) => match raw.parse::<i128>() {
                    Ok(number) => {
                        previous = Some(number);
                        number.to_string()
                    }
                    Err(_) => {
                        previous = None;
                        raw
                    }
                },
                None => {
                    // Clang omits implicit enum initializers from the JSON dump.
                    let next = previous.map(|value| value + 1).unwrap_or(0);
                    previous = Some(next);
                    next.to_string()
                }
            };
            constants.push((const_name.to_string(), value));
        }
    }
    Some(AstDecl::Enum { name, constants })
}

fn walk_ast(
    node: &Value,
    enum_names: &HashMap<String, String>,
    decls: &mut Vec<AstDecl>,
    seen_records: &mut HashSet<String>,
) {
    match node.get("kind").and_then(Value::as_str) {
        Some("RecordDecl") => {
            if let Some(decl) = extract_record(node, seen_records) {
                decls.push(decl);
            }
        }
        Some("EnumDecl") => {
            if let Some(decl) = extract_enum(node, enum_names) {
                decls.push(decl);
            }
        }
        _ => {}
    }
    if let Some(inner) = node.get("inner").and_then(Value::as_array) {
        for child in inner {
            walk_ast(child, enum_names, decls, seen_records);
        }
    }
}

/// Walk a Clang `-ast-dump=json` tree and extract named record and enum declarations.
pub fn parse_clang_ast(ast_json: &str) -> Result<Vec<AstDecl>, String> {
    let root: Value = serde_json::from_str(ast_json)
        .map_err(|error| format!("invalid clang AST JSON: {error}"))?;
    let mut enum_names = HashMap::new();
    collect_enum_typedef_names(&root, &mut enum_names);
    let mut decls = Vec::new();
    let mut seen_records = HashSet::new();
    walk_ast(&root, &enum_names, &mut decls, &mut seen_records);
    Ok(decls)
}

fn parse_layout_trailer(text: &str) -> Option<(u64, u64)> {
    let start = text.find("[sizeof=")?;
    let rest = &text[start + "[sizeof=".len()..];
    let comma = rest.find(',')?;
    let size = rest[..comma].trim().parse::<u64>().ok()?;
    let align_part = rest[comma + 1..].trim_start().strip_prefix("align=")?;
    let digits: String = align_part
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    let align = digits.parse::<u64>().ok()?;
    Some((size, align))
}

fn layout_field_name(rest: &str) -> Option<String> {
    if rest.ends_with(' ') || rest.ends_with('\t') {
        // Anonymous bitfields are printed without a field name.
        return None;
    }
    let trimmed = rest.trim().trim_end_matches(';').trim_end();
    let name = trimmed.split_whitespace().last()?;
    if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        Some(name.to_string())
    } else {
        None
    }
}

/// Attach sizes, alignments and field offsets from `clang -fdump-record-layouts`
/// output to the matching AST declarations.
pub fn merge_layout(decls: &mut [AstDecl], layout_txt: &str) -> Result<(), String> {
    let mut record_index: HashMap<String, usize> = HashMap::new();
    for (index, decl) in decls.iter().enumerate() {
        if let AstDecl::Record { name, .. } = decl {
            record_index.entry(name.clone()).or_insert(index);
        }
    }

    let mut current: Option<usize> = None;
    for line in layout_txt.lines() {
        if let Some(rest) = line.trim_start().strip_prefix("0 | ") {
            // A record header has exactly one space after the bar; field lines
            // have at least three spaces and therefore start with a space here.
            if !rest.starts_with(' ') {
                let header = rest
                    .strip_prefix("struct ")
                    .or_else(|| rest.strip_prefix("union "));
                if let Some(after) = header {
                    let name = after.split_whitespace().next().unwrap_or("");
                    current = record_index.get(name).copied();
                    continue;
                }
            }
        }

        if let Some((size, align)) = parse_layout_trailer(line) {
            if let Some(index) = current {
                if let AstDecl::Record {
                    size: slot_size,
                    align: slot_align,
                    ..
                } = &mut decls[index]
                {
                    *slot_size = Some(size);
                    *slot_align = Some(align);
                }
            }
            current = None;
            continue;
        }

        let Some(index) = current else {
            continue;
        };
        let Some((offset_part, rest)) = line.split_once(" | ") else {
            continue;
        };
        let offset_trim = offset_part.trim();
        if offset_trim.is_empty() || !offset_trim.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        // Direct fields of the current record are indented by exactly three
        // spaces after the bar (`|   field`); nested sub-record fields use four
        // or more spaces (`|     field`) and must not be matched against the
        // parent's field names.
        let after_delimiter = rest;
        let leading_spaces = after_delimiter.len() - after_delimiter.trim_start_matches(' ').len();
        if leading_spaces != 2 {
            continue;
        }
        let Some(field_name) = layout_field_name(after_delimiter) else {
            continue;
        };
        let Ok(offset) = offset_trim.parse::<u64>() else {
            continue;
        };
        if let AstDecl::Record { fields, .. } = &mut decls[index] {
            if let Some(field) = fields
                .iter_mut()
                .find(|field| field.name == field_name && field.offset.is_none())
            {
                field.offset = Some(offset);
            }
        }
    }
    Ok(())
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let text = serde_json::to_string_pretty(value)
        .with_context(|| format!("serialising {}", path.display()))?;
    fs::write(path, format!("{text}\n")).with_context(|| format!("writing {}", path.display()))
}

/// Build the six inventory JSON files from the raw extraction directory.
pub fn build_inventory(raw_dir: &Path, out_dir: &Path) -> Result<InventoryStats> {
    let read_raw = |name: &str| -> Result<String> {
        let path = raw_dir.join(name);
        fs::read_to_string(&path).with_context(|| format!("reading raw input {}", path.display()))
    };

    let provenance: Provenance =
        serde_json::from_str(&read_raw("meta.json")?).context("parsing meta.json")?;
    let help_text = read_raw("help.txt")?;
    let formats_text = read_raw("formats.txt")?;
    let nm_text = read_raw("nm.txt")?;
    let ast_json = read_raw("ast.json")?;
    let layout_text = read_raw("layout.txt")?;

    let commands = parse_help_commands(&help_text);
    let mut options = parse_help_options(&help_text);
    options.sort_by(|a, b| a.name.cmp(&b.name));
    let mut formats = parse_formats_list(&formats_text);
    formats.sort_by(|a, b| a.name.cmp(&b.name).then(a.module.cmp(&b.module)));
    let symbols = parse_symbols(&nm_text);

    let mut decls = parse_clang_ast(&ast_json).map_err(anyhow::Error::msg)?;
    merge_layout(&mut decls, &layout_text).map_err(anyhow::Error::msg)?;

    let mut structs = Vec::new();
    let mut enums = Vec::new();
    for decl in &decls {
        match decl {
            AstDecl::Record {
                name,
                kind,
                fields,
                size,
                align,
            } => {
                let (Some(size), Some(align)) = (*size, *align) else {
                    bail!("record `{name}` has no layout in layout.txt");
                };
                let mut out_fields = Vec::with_capacity(fields.len());
                for field in fields {
                    let Some(offset) = field.offset else {
                        bail!("field `{name}.{}` has no offset in layout.txt", field.name);
                    };
                    out_fields.push(StructField {
                        name: field.name.clone(),
                        c_type: field.c_type.clone(),
                        offset,
                    });
                }
                structs.push(StructEntry {
                    name: name.clone(),
                    kind: kind.clone(),
                    size,
                    align,
                    fields: out_fields,
                });
            }
            AstDecl::Enum { name, constants } => {
                enums.push(EnumEntry {
                    name: name.clone(),
                    constants: constants
                        .iter()
                        .map(|(name, value)| EnumConstant {
                            name: name.clone(),
                            value: value.clone(),
                        })
                        .collect(),
                });
            }
        }
    }
    structs.sort_by(|a, b| a.name.cmp(&b.name));
    enums.sort_by(|a, b| a.name.cmp(&b.name));

    let stats = InventoryStats {
        commands: commands.len(),
        options: options.len(),
        formats: formats.len(),
        symbols: symbols.len(),
        structs: structs.len(),
        enums: enums.len(),
    };

    fs::create_dir_all(out_dir)
        .with_context(|| format!("creating output directory {}", out_dir.display()))?;
    write_json(
        &out_dir.join("commands.json"),
        &CommandsFile {
            provenance: provenance.clone(),
            commands,
        },
    )?;
    write_json(
        &out_dir.join("options.json"),
        &OptionsFile {
            provenance: provenance.clone(),
            options,
        },
    )?;
    write_json(
        &out_dir.join("formats.json"),
        &FormatsFile {
            provenance: provenance.clone(),
            formats,
        },
    )?;
    write_json(
        &out_dir.join("symbols.json"),
        &SymbolsFile {
            provenance: provenance.clone(),
            symbols,
        },
    )?;
    write_json(
        &out_dir.join("structs.json"),
        &StructsFile {
            provenance: provenance.clone(),
            structs,
        },
    )?;
    write_json(
        &out_dir.join("enums.json"),
        &EnumsFile { provenance, enums },
    )?;

    Ok(stats)
}
