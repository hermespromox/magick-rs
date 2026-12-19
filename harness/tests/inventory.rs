use std::fs;
use std::path::{Path, PathBuf};

use magick_harness::inventory::*;

const REFERENCE_VERSION: &str = "7.1.2-38";
const COMMIT_SHA: &str = "66f4398441a0cdc08324962a98b0c472f7df0cee";

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("harness crate lives directly under the workspace root")
        .to_path_buf()
}

fn read_inventory<T: serde::de::DeserializeOwned>(name: &str) -> T {
    let path = repo_root().join("inventory").join(name);
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    serde_json::from_str(&text)
        .unwrap_or_else(|error| panic!("cannot parse {}: {error}", path.display()))
}

#[test]
fn parses_formats_list() {
    let sample = "   PNG* PNG         rw-   Portable Network Graphics\n   JPEG* JPEG        rw-   Joint Photographic Experts Group JFIF\n";
    let f = parse_formats_list(sample);
    assert_eq!(f.len(), 2);
    assert_eq!(f[0].name, "PNG*");
    assert_eq!(f[0].mode, "rw-");
    assert_eq!(f[1].module, "JPEG");
}

#[test]
fn parses_formats_list_without_module_column() {
    let sample = "   Format  Mode  Description\n-------------------------------------------------------------------------------\n      PNG* rw-   Portable Network Graphics\n      SANE  r--   SANE scanner\n             continuation line is skipped\n      A* -w-   Raw alpha samples\n";
    let f = parse_formats_list(sample);
    assert_eq!(f.len(), 3);
    assert_eq!(f[0].name, "PNG*");
    assert_eq!(f[0].module, "");
    assert_eq!(f[0].mode, "rw-");
    assert_eq!(f[0].description, "Portable Network Graphics");
    assert_eq!(f[1].name, "SANE");
    assert_eq!(f[1].mode, "r--");
    assert_eq!(f[2].name, "A*");
    assert_eq!(f[2].mode, "-w-");
}

#[test]
fn parses_defined_symbols_only() {
    let nm = "0000000000001234 T MagickGenImage\n                 U free\n0000000000002000 T MagickCoreGenesis\n";
    assert_eq!(
        parse_symbols(nm),
        vec![
            "MagickCoreGenesis".to_string(),
            "MagickGenImage".to_string()
        ]
    );
}

#[test]
fn parses_symbols_sorted_and_deduped() {
    let nm = "0000000000000001 T Beta\n0000000000000002 T Alpha\n0000000000000003 T Beta\n0000000000000004 W Weak\n0000000000000005 D Data\n";
    assert_eq!(
        parse_symbols(nm),
        vec![
            "Alpha".to_string(),
            "Beta".to_string(),
            "Data".to_string(),
            "Weak".to_string()
        ]
    );
}

#[test]
fn parses_clang_ast_struct_union_enum() {
    let ast = r#"{"kind":"TranslationUnitDecl","inner":[
      {"kind":"RecordDecl","name":"_PixelInfo","tagUsed":"struct","inner":[
        {"kind":"FieldDecl","name":"red","type":{"qualType":"double"}},
        {"kind":"FieldDecl","name":"green","type":{"qualType":"double"}}]},
      {"kind":"RecordDecl","name":"_PixelPacket","tagUsed":"union","inner":[
        {"kind":"FieldDecl","name":"v","type":{"qualType":"unsigned short"}}]},
      {"kind":"EnumDecl","name":"ColorspaceType","inner":[
        {"kind":"EnumConstantDecl","name":"UndefinedColorspace","inner":[
          {"kind":"ConstantExpr","value":"0"}]}]}]}"#;
    let d = parse_clang_ast(ast).unwrap();
    assert_eq!(d.len(), 3);
    assert!(
        matches!(&d[0], AstDecl::Record { kind, fields, .. } if kind == "struct" && fields.len() == 2)
    );
    assert!(matches!(&d[1], AstDecl::Record { kind, .. } if kind == "union"));
    assert!(
        matches!(&d[2], AstDecl::Enum { constants, .. } if constants[0].0 == "UndefinedColorspace")
    );
}

#[test]
fn skips_forward_declarations_and_anonymous_fields() {
    let ast = r#"{"kind":"TranslationUnitDecl","inner":[
      {"kind":"RecordDecl","name":"_Image","tagUsed":"struct"},
      {"kind":"RecordDecl","name":"_Image","tagUsed":"struct","completeDefinition":true,"inner":[
        {"kind":"FieldDecl","name":"columns","type":{"qualType":"size_t"}},
        {"kind":"FieldDecl","type":{"qualType":"unsigned int"}},
        {"kind":"FieldDecl","name":"flags","type":{"qualType":"unsigned int"}}]}]}"#;
    let d = parse_clang_ast(ast).unwrap();
    assert_eq!(d.len(), 1);
    match &d[0] {
        AstDecl::Record { name, fields, .. } => {
            assert_eq!(name, "_Image");
            assert_eq!(fields.len(), 2);
            assert_eq!(fields[0].name, "columns");
            assert_eq!(fields[1].name, "flags");
        }
        _ => panic!("expected record"),
    }
}

#[test]
fn parses_typedef_named_c_enum_and_implicit_values() {
    let ast = r#"{"kind":"TranslationUnitDecl","inner":[
      {"kind":"EnumDecl","id":"0xe1","inner":[
        {"kind":"EnumConstantDecl","name":"UndefinedColorspace"},
        {"kind":"EnumConstantDecl","name":"CMYColorspace"},
        {"kind":"EnumConstantDecl","name":"ExplicitColorspace","inner":[
          {"kind":"ConstantExpr","value":"10"}]},
        {"kind":"EnumConstantDecl","name":"AfterExplicit"}]},
      {"kind":"TypedefDecl","name":"ColorspaceType","type":{"qualType":"enum ColorspaceType"},"inner":[
        {"kind":"ElaboratedType","ownedTagDecl":{"id":"0xe1","kind":"EnumDecl","name":""}}]}]}"#;
    let d = parse_clang_ast(ast).unwrap();
    assert_eq!(d.len(), 1);
    match &d[0] {
        AstDecl::Enum { name, constants } => {
            assert_eq!(name, "ColorspaceType");
            assert_eq!(
                constants,
                &vec![
                    ("UndefinedColorspace".to_string(), "0".to_string()),
                    ("CMYColorspace".to_string(), "1".to_string()),
                    ("ExplicitColorspace".to_string(), "10".to_string()),
                    ("AfterExplicit".to_string(), "11".to_string()),
                ]
            );
        }
        _ => panic!("expected enum"),
    }
}

#[test]
fn merges_clang_layout_offsets() {
    let ast = r#"{"kind":"TranslationUnitDecl","inner":[{"kind":"RecordDecl","name":"_PixelInfo","tagUsed":"struct","inner":[
      {"kind":"FieldDecl","name":"red","type":{"qualType":"double"}},{"kind":"FieldDecl","name":"green","type":{"qualType":"double"}}]}]}"#;
    let layout = "*** Dumping AST Record Layout\n    0 | struct _PixelInfo\n    0 |   double red\n    8 |   double green\n      | [sizeof=16, align=8]\n";
    let mut d = parse_clang_ast(ast).unwrap();
    merge_layout(&mut d, layout).unwrap();
    match &d[0] {
        AstDecl::Record {
            fields,
            size,
            align,
            ..
        } => {
            assert_eq!(fields[0].offset, Some(0));
            assert_eq!(fields[1].offset, Some(8));
            assert_eq!(*size, Some(16));
            assert_eq!(*align, Some(8));
        }
        _ => panic!("expected record"),
    }
}

#[test]
fn merges_union_layout_and_ignores_unknown_records() {
    let ast = r#"{"kind":"TranslationUnitDecl","inner":[{"kind":"RecordDecl","name":"_PixelPacket","tagUsed":"union","inner":[
      {"kind":"FieldDecl","name":"v","type":{"qualType":"unsigned short"}},{"kind":"FieldDecl","name":"q","type":{"qualType":"unsigned int"}}]}]}"#;
    let layout = "*** Dumping AST Record Layout\n         0 | struct _Unknown\n         0 |   int x\n           | [sizeof=4, align=4]\n\n*** Dumping AST Record Layout\n         0 | union _PixelPacket\n         0 |   unsigned short v\n         0 |   unsigned int q\n           | [sizeof=4, align=4]\n";
    let mut d = parse_clang_ast(ast).unwrap();
    merge_layout(&mut d, layout).unwrap();
    match &d[0] {
        AstDecl::Record {
            fields,
            size,
            align,
            ..
        } => {
            assert_eq!(fields[0].offset, Some(0));
            assert_eq!(fields[1].offset, Some(0));
            assert_eq!(*size, Some(4));
            assert_eq!(*align, Some(4));
        }
        _ => panic!("expected record"),
    }
}

#[test]
fn probe_and_layout_probe_sources_include_headers() {
    let probe = probe_source(&["MagickCore/MagickCore.h", "MagickWand/MagickWand.h"]);
    assert!(probe.contains("#include <MagickCore/MagickCore.h>"));
    assert!(probe.contains("#include <MagickWand/MagickWand.h>"));
    assert!(probe.contains("int main(void)"));
    let ast = r#"{"kind":"TranslationUnitDecl","inner":[{"kind":"RecordDecl","name":"_PixelInfo","tagUsed":"struct","inner":[
      {"kind":"FieldDecl","name":"red","type":{"qualType":"double"}}]}]}"#;
    let decls = parse_clang_ast(ast).unwrap();
    let layout = layout_probe_source(&decls);
    assert!(layout.contains("sizeof(struct _PixelInfo)"));
}

#[test]
fn parses_help_commands_and_options() {
    let help = "\nImage Settings:\n  -adjoin              join images into a single multi-image file\n  -affine matrix       affine transform matrix\n  -alpha option        activate, deactivate, reset, or set the alpha channel\n  -authenticate password\n                       decipher image with this password\n  -format \"string\"     output formatted image characteristics\n";
    let commands = parse_help_commands(help);
    assert_eq!(commands.len(), 5);
    assert_eq!(commands[0].name, "-adjoin");
    assert_eq!(
        commands[0].summary,
        "join images into a single multi-image file"
    );
    assert_eq!(commands[3].name, "-authenticate");
    assert_eq!(commands[3].summary, "decipher image with this password");

    let options = parse_help_options(help);
    assert_eq!(options[1].name, "-affine");
    assert_eq!(options[1].arguments, vec!["matrix".to_string()]);
    assert_eq!(options[3].arguments, vec!["password".to_string()]);
    assert_eq!(options[4].arguments, vec!["\"string\"".to_string()]);
}

#[test]
fn merge_layout_ignores_nested_subrecord_field_name_collisions() {
    let ast = r#"{"kind":"TranslationUnitDecl","inner":[{"kind":"RecordDecl","name":"_Parent","tagUsed":"struct","completeDefinition":true,"inner":[
      {"kind":"FieldDecl","name":"child","type":{"qualType":"struct _Child"}},
      {"kind":"FieldDecl","name":"alpha_trait","type":{"qualType":"unsigned int"}},
      {"kind":"FieldDecl","name":"signature","type":{"qualType":"char *"}}]}]}"#;
    let layout = "*** Dumping AST Record Layout\n         0 | struct _Parent\n         0 |   struct _Child child\n         0 |     unsigned int alpha_trait\n         4 |     char * signature\n        16 |   unsigned int alpha_trait\n        24 |   char * signature\n           | [sizeof=32, align=8]\n";
    let mut decls = parse_clang_ast(ast).unwrap();
    merge_layout(&mut decls, layout).unwrap();
    match &decls[0] {
        AstDecl::Record {
            fields,
            size,
            align,
            ..
        } => {
            assert_eq!(fields[0].name, "child");
            assert_eq!(fields[0].offset, Some(0));
            assert_eq!(fields[1].name, "alpha_trait");
            assert_eq!(fields[1].offset, Some(16));
            assert_eq!(fields[2].name, "signature");
            assert_eq!(fields[2].offset, Some(24));
            assert_eq!(*size, Some(32));
            assert_eq!(*align, Some(8));
        }
        _ => panic!("expected record"),
    }
}

#[test]
fn build_inventory_errors_when_record_has_no_layout() {
    let dir = tempfile::tempdir().unwrap();
    let raw = dir.path().join("raw");
    let out = dir.path().join("out");
    fs::create_dir_all(&raw).unwrap();
    fs::write(
        raw.join("meta.json"),
        r#"{"reference_version":"7.1.2-38","commit_sha":"66f4398441a0cdc08324962a98b0c472f7df0cee","configs":["q16"],"command":"test"}"#,
    )
    .unwrap();
    fs::write(raw.join("help.txt"), "").unwrap();
    fs::write(raw.join("formats.txt"), "").unwrap();
    fs::write(raw.join("nm.txt"), "").unwrap();
    fs::write(
        raw.join("ast.json"),
        r#"{"kind":"TranslationUnitDecl","inner":[
          {"kind":"RecordDecl","name":"_WithLayout","tagUsed":"struct","completeDefinition":true,"inner":[
            {"kind":"FieldDecl","name":"a","type":{"qualType":"int"}}]},
          {"kind":"RecordDecl","name":"_MissingLayout","tagUsed":"struct","completeDefinition":true,"inner":[
            {"kind":"FieldDecl","name":"b","type":{"qualType":"int"}}]}]}"#,
    )
    .unwrap();
    fs::write(
        raw.join("layout.txt"),
        "*** Dumping AST Record Layout\n         0 | struct _WithLayout\n         0 |   int a\n           | [sizeof=4, align=4]\n",
    )
    .unwrap();

    let error = build_inventory(&raw, &out).expect_err("missing layout must be an error");
    let message = format!("{error:#}");
    assert!(
        message.contains("_MissingLayout"),
        "error should name the record without layout, got: {message}"
    );
}

#[test]
fn committed_inventory_has_provenance_and_expected_counts() {
    let commands: CommandsFile = read_inventory("commands.json");
    let options: OptionsFile = read_inventory("options.json");
    let formats: FormatsFile = read_inventory("formats.json");
    let symbols: SymbolsFile = read_inventory("symbols.json");
    let structs: StructsFile = read_inventory("structs.json");
    let enums: EnumsFile = read_inventory("enums.json");

    for provenance in [
        &commands.provenance,
        &options.provenance,
        &formats.provenance,
        &symbols.provenance,
        &structs.provenance,
        &enums.provenance,
    ] {
        assert_eq!(provenance.reference_version, REFERENCE_VERSION);
        assert_eq!(provenance.commit_sha, COMMIT_SHA);
        assert_eq!(provenance.configs, vec!["q16".to_string()]);
        assert!(provenance.command.contains("run_inventory.sh"));
    }

    assert!(formats.formats.len() > 100);
    let png = formats
        .formats
        .iter()
        .find(|entry| entry.name == "PNG*")
        .expect("PNG* format present");
    assert_eq!(png.mode, "rw-");
    assert!(!png.description.is_empty());

    assert!(symbols.symbols.len() > 1000);
    assert!(symbols.symbols.contains(&"MagickCoreGenesis".to_string()));
    assert!(symbols.symbols.contains(&"MagickWandGenesis".to_string()));
    assert!(symbols.symbols.windows(2).all(|pair| pair[0] < pair[1]));

    assert!(commands.commands.len() > 200);
    let adjoin = commands
        .commands
        .iter()
        .find(|entry| entry.name == "-adjoin")
        .expect("-adjoin command present");
    assert!(!adjoin.summary.is_empty());
    let affine = options
        .options
        .iter()
        .find(|entry| entry.name == "-affine")
        .expect("-affine option present");
    assert_eq!(affine.arguments, vec!["matrix".to_string()]);
    assert!(options
        .options
        .iter()
        .all(|entry| !entry.summary.is_empty()));

    assert!(structs.structs.len() > 30);
    for record in &structs.structs {
        assert!(record.size > 0, "record {} has zero size", record.name);
        assert!(record.align > 0, "record {} has zero align", record.name);
        for field in &record.fields {
            assert!(
                field.offset < record.size,
                "field {}.{} offset {} outside size {}",
                record.name,
                field.name,
                field.offset,
                record.size
            );
        }
    }
    let image = structs
        .structs
        .iter()
        .find(|entry| entry.name == "_Image")
        .expect("_Image struct present");
    assert!(image.size > 1000);
    assert_eq!(image.fields.len(), 86);
    let field_offset = |record: &StructEntry, field_name: &str| -> u64 {
        record
            .fields
            .iter()
            .find(|field| field.name == field_name)
            .unwrap_or_else(|| panic!("{}.{field_name} present", record.name))
            .offset
    };
    assert_eq!(field_offset(image, "columns"), 32);
    assert_eq!(field_offset(image, "alpha_trait"), 828);
    assert_eq!(field_offset(image, "fuzz"), 664);
    assert_eq!(field_offset(image, "signature"), 13392);
    let image_info = structs
        .structs
        .iter()
        .find(|entry| entry.name == "_ImageInfo")
        .expect("_ImageInfo struct present");
    assert_eq!(field_offset(image_info, "colorspace"), 520);
    let draw_info = structs
        .structs
        .iter()
        .find(|entry| entry.name == "_DrawInfo")
        .expect("_DrawInfo struct present");
    assert_eq!(field_offset(draw_info, "alpha"), 820);
    assert_eq!(field_offset(draw_info, "debug"), 1052);
    assert_eq!(field_offset(draw_info, "signature"), 1056);
    assert_eq!(field_offset(draw_info, "id"), 1112);
    let element_reference = structs
        .structs
        .iter()
        .find(|entry| entry.name == "_ElementReference")
        .expect("_ElementReference struct present");
    assert_eq!(field_offset(element_reference, "signature"), 184);
    assert!(structs
        .structs
        .iter()
        .all(|entry| entry.kind == "struct" || entry.kind == "union"));

    let colorspace = enums
        .enums
        .iter()
        .find(|entry| entry.name == "ColorspaceType")
        .expect("ColorspaceType enum present");
    let undefined = colorspace
        .constants
        .iter()
        .find(|constant| constant.name == "UndefinedColorspace")
        .expect("UndefinedColorspace constant present");
    assert_eq!(undefined.value, "0");
    assert!(colorspace
        .constants
        .iter()
        .any(|c| c.name == "sRGBColorspace"));
    assert!(
        enums.enums.iter().any(|entry| entry.name == "QuantumType"
            && entry.constants.iter().any(|c| c.name == "UndefinedQuantum")),
        "quantum enum constants present"
    );
}
