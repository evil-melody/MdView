//! 格式转换核心（`convert` + 第二格式 office 族）边界用例。
//!
//! 覆盖：空文档、代码块（围栏/行内/空块/块内特殊字符）、表格、图片引用、
//! 特殊字符（& < > / 反引号 / emoji），以及 office 族（docx/xlsx/pptx）内容级断言。
//! 只依赖 lib 的公开 API（convert::convert / text / office 读回器），不改实现。

use mdview_lib::convert;
use mdview_lib::office;

/// 富内容 fixture：标题 + 段落（特殊字符/emoji/行内代码）+ 围栏代码块 + 表格。
const RICH_MD: &str = "# 标题 T & U\n\n段落 / `code` 🚀 a &amp; 原文\n\n```rust\nlet a = 1 < 2 && x > y;\nlet b = `quoted`;\n```\n\n| 名称 | 备注 |\n| --- | --- |\n| Alice | x,y |\n| 表情 | 🎉 |\n";

// ---------------------------------------------------------------- helpers

fn convert_ok(input: &str, from: &str, to: &str) -> convert::ConvertOutput {
    convert::convert(input.as_bytes(), from, to).unwrap_or_else(|e| panic!("{from} -> {to} 失败: {e}"))
}

fn text_of(out: &convert::ConvertOutput) -> String {
    String::from_utf8(out.data.clone()).expect("文本格式产物不是合法 UTF-8")
}

// ------------------------------------------------------------- 空文档

#[test]
fn empty_doc_all_targets_do_not_panic() {
    for to in ["html", "txt", "docx", "xlsx", "pptx"] {
        let out = convert_ok("", "md", to);
        match to {
            "html" => {
                let s = text_of(&out);
                assert!(s.starts_with("<!DOCTYPE html>"), "{s}");
            }
            "txt" => {
                assert!(text_of(&out).trim().is_empty());
                assert!(out.is_text);
            }
            "docx" | "xlsx" | "pptx" => {
                assert!(out.data.starts_with(b"PK"), "{to} 空文档产物不是合法 zip");
                assert!(!out.is_text);
            }
            _ => {}
        }
    }
    // md→csv 不在 can_convert 矩阵内（矩阵为单一事实来源），
    // 函数级直测 text::md_to_csv：空输入必须出空产物。
    assert!(mdview_lib::convert::text::md_to_csv("").is_empty());
}

#[test]
fn whitespace_only_doc_is_empty_like() {
    let out = convert_ok("  \n\t\n", "md", "txt");
    assert!(text_of(&out).trim().is_empty());
    // docx 读回空文档不报错
    let docx = convert_ok("   \n", "md", "docx");
    let back = office::docx_to_md(&docx.data).unwrap_or_else(|e| panic!("空 docx 读回失败: {e}"));
    assert!(back.trim().is_empty(), "实际: {back:?}");
}

// ------------------------------------------------------------- 代码块

#[test]
fn code_block_md_to_html_escapes_special_chars() {
    let s = text_of(&convert_ok("```rust\nlet a = 1 < 2 && x > y;\n```", "md", "html"));
    assert!(s.contains("<pre><code class=\"language-rust\">"), "{s}");
    assert!(s.contains("let a = 1 &lt; 2 &amp;&amp; x &gt; y;"), "代码内 & < > 必须转义, {s}");
    assert!(!s.contains("```"), "围栏标记不得泄漏进 HTML, {s}");
}

#[test]
fn code_block_md_to_txt_keeps_content_drops_markers() {
    let t = text_of(&convert_ok("```\na = 1\nb = 2\n```\n行内 `x` 代码", "md", "txt"));
    assert!(t.contains("a = 1"), "{t}");
    assert!(t.contains("b = 2"), "{t}");
    assert!(t.contains("x"), "{t}");
    assert!(!t.contains("```"), "围栏须去除, {t}");
    assert!(!t.contains('`'), "行内反引号须去除, {t}");
}

#[test]
fn empty_code_block_all_targets_ok() {
    for to in ["html", "txt", "docx", "xlsx", "pptx"] {
        let out = convert_ok("```\n```\n", "md", to);
        assert!(
            (to == "docx" || to == "xlsx" || to == "pptx")
                .then(|| out.data.starts_with(b"PK"))
                .unwrap_or(out.is_text),
            "空代码块 {to} 产物形态异常"
        );
    }
}

#[test]
fn code_block_docx_content_survives_roundtrip() {
    let md = "步骤说明\n\n```\nfn main() { println!(\"hi\"); }\n```\n";
    let docx = convert_ok(md, "md", "docx");
    let back = office::docx_to_md(&docx.data).expect("docx 读回失败");
    assert!(back.contains("fn main() { println!(\"hi\"); }"), "代码块内容丢失: {back}");
}

// ------------------------------------------------------------- 表格

#[test]
fn table_md_to_html_keeps_cells() {
    let html = text_of(&convert_ok(RICH_MD, "md", "html"));
    assert!(html.contains("<table>"), "{html}");
    assert!(html.contains("<td>Alice</td>"), "表格单元格须进 HTML, {html}");
}

#[test]
fn table_md_to_csv_keeps_comma_field_quoted() {
    // md→csv 被矩阵拒绝（见空文档用例说明），函数级直测 md_to_csv。
    let csv = mdview_lib::convert::text::md_to_csv(RICH_MD);
    assert!(csv.contains("名称,备注"), "{csv}");
    assert!(csv.contains("Alice,\"x,y\""), "逗号字段须被引号包裹, {csv}");
}

#[test]
fn csv_with_quotes_and_commas_roundtrip_via_md() {
    // CSV 字段内逗号 + 双引号（`""` 转义）：csv→md 还原，md→csv 重新转义。
    let csv_in = "name,note\nAlice,\"x,y \"\"q\"\"\"\n";
    let md = text_of(&convert_ok(csv_in, "csv", "md"));
    assert!(md.contains("| name | note |"), "{md}");
    assert!(md.contains("| Alice | x,y \"q\" |"), "CSV 转义须还原, {md}");
    let csv_back = mdview_lib::convert::text::md_to_csv(&md);
    assert!(csv_back.contains("\"x,y \"\"q\"\"\""), "md -> csv 须重新转义, {csv_back}");
}

#[test]
fn md_without_table_csv_is_single_column() {
    let csv = mdview_lib::convert::text::md_to_csv("# 标题\n\n行一\n行二\n");
    let rows: Vec<&str> = csv.lines().collect();
    assert_eq!(rows.len(), 3, "{csv}");
    assert!(!rows.iter().any(|r| r.contains(',')), "无表格不得出多列, {csv}");
}

// ------------------------------------------------------------- 图片引用

#[test]
fn image_md_to_html_keeps_src_and_alt() {
    let s = text_of(&convert_ok("![架构图](img/arch.png)", "md", "html"));
    assert!(s.contains("<img src=\"img/arch.png\" alt=\"架构图\""), "{s}");
}

#[test]
fn image_path_with_spaces_html_to_md_percent_encoded() {
    let md = text_of(&convert_ok(r#"<img src="a b.png" alt="图">"#, "html", "md"));
    assert!(md.contains("![图](a%20b.png)"), "本地路径空格须百分号编码, {md}");
}

#[test]
fn image_md_to_office_does_not_crash() {
    // 已知边界：office 族当前不内嵌图片（md 枢纽丢弃图片事件），
    // 断言「不崩溃 + 合法 zip」，图片嵌入为遗留风险（见报告未覆盖项）。
    for to in ["docx", "xlsx", "pptx"] {
        let out = convert_ok("![图](a.png)\n\n正文", "md", to);
        assert!(out.data.starts_with(b"PK"), "{to} 含图片 md 产物不是合法 zip");
    }
}

// ------------------------------------------------------------- 特殊字符

#[test]
fn special_chars_md_to_html_are_escaped() {
    let s = text_of(&convert_ok("T & U <3 `c` / 🚀", "md", "html"));
    assert!(s.contains("T &amp; U"), "& 须转义, {s}");
    assert!(s.contains("<code>c</code>"), "行内代码须成 <code>, {s}");
    assert!(s.contains("🚀"), "emoji 须原样保留, {s}");
    assert!(s.contains("&lt;3"), "裸 < 须转义, {s}");
}

#[test]
fn special_chars_md_to_txt_keeps_visible_text() {
    let t = text_of(&convert_ok("T & U <3 `c` / 🚀", "md", "txt"));
    for frag in ["T & U", "c", "/ 🚀"] {
        assert!(t.contains(frag), "缺 {frag}: {t}");
    }
    assert!(!t.contains('`'), "标记须去除, {t}");
}

#[test]
fn special_chars_docx_roundtrip_preserves_ampersand_and_emoji() {
    let docx = convert_ok("T & U <3 / `c` 🚀\n", "md", "docx");
    let back = office::docx_to_md(&docx.data).expect("docx 读回失败");
    assert!(back.contains("T & U"), "实体转义破坏 &: {back}");
    assert!(back.contains("🚀"), "emoji 丢失: {back}");
}

#[test]
fn html_named_and_numeric_entities_roundtrip_to_md() {
    let html = "<p>a &amp; b &lt; c &gt; d &#39; e &#x26; f</p>";
    let md = text_of(&convert_ok(html, "html", "md"));
    assert!(md.contains("a & b < c > d"), "{md}");
    assert!(md.contains("' e"), "数字十进制实体须解码: {md}");
    assert!(md.contains(" f"), "数字十六进制实体须解码: {md}");
}

// ------------------------------------------------------------- 第二格式：office 族内容断言

#[test]
fn xlsx_content_roundtrip_with_table_and_emoji() {
    let xlsx = convert_ok(RICH_MD, "md", "xlsx");
    let back = office::xlsx_to_md(&xlsx.data).expect("xlsx 读回失败");
    assert!(back.contains("Alice"), "表格数据丢失: {back}");
    assert!(back.contains("🎉"), "emoji 丢失: {back}");
}

#[test]
fn pptx_slides_from_md_headings_paragraphs_and_table() {
    let md = "# 幻灯片 1\n\n标题行🚀\n\n正文 **加粗** 段落\n\n| 甲 | 乙 |\n| --- | --- |\n| 1 | 2 |\n";
    let pptx = convert_ok(md, "md", "pptx");
    let outline = office::pptx_outline(&pptx.data).expect("pptx 大纲读取失败");
    assert_eq!(outline.len(), 1, "{outline:?}");
    assert_eq!(outline[0], "标题行🚀", "标题 emoji 丢失: {outline:?}");
    let slide = office::pptx_slide_data(&pptx.data, 0).expect("pptx 单页读取失败");
    assert!(slide.text.contains("正文"), "{:?}", slide.text);
    assert!(slide.text.contains("甲"), "表格行须进正文, {:?}", slide.text);
}

#[test]
fn pptx_empty_md_produces_default_slide_zip() {
    let pptx = convert_ok("", "md", "pptx");
    assert!(pptx.data.starts_with(b"PK"));
    let outline = office::pptx_outline(&pptx.data).expect("空 pptx 大纲读取失败");
    assert_eq!(outline.len(), 1, "空 md 须落一张默认幻灯片: {outline:?}");
}

#[test]
fn rich_doc_office_family_all_readable_back() {
    // 富内容 fixture 依次走 docx / xlsx 读回器，内容级断言（非仅 PK 前缀）。
    let docx = convert_ok(RICH_MD, "md", "docx");
    let back = office::docx_to_md(&docx.data).expect("docx 读回失败");
    assert!(back.contains("# 标题 T & U"), "标题/& 丢失: {back}");
    assert!(back.contains("| Alice | x,y |"), "表格丢失: {back}");

    let xlsx = convert_ok(RICH_MD, "md", "xlsx");
    let back = office::xlsx_to_md(&xlsx.data).expect("xlsx 读回失败");
    assert!(back.contains("Alice"), "表格数据丢失: {back}");
}

// ------------------------------------------------------------- 错误路径

#[test]
fn unsupported_source_or_target_rejected() {
    assert!(matches!(
        convert::convert(b"x", "zip", "md"),
        Err(e) if e.contains("不支持的源格式")
    ));
    assert!(matches!(
        convert::convert(b"x", "md", "bin"),
        Err(e) if e.contains("不支持的目标格式")
    ));
    // pdf 目标必须由前端承担，后端显式拒绝
    assert!(matches!(
        convert::convert(b"# x", "md", "pdf"),
        Err(e) if e.contains("前端")
    ));
}

#[test]
fn normalize_and_supported_targets_shape() {
    use convert::Format;
    assert_eq!(
        convert::normalize_format(" .Docx ").unwrap(),
        Format::Docx
    );
    assert_eq!(convert::normalize_format("htm").unwrap(), Format::Html);
    assert!(convert::normalize_format("epub").is_none());
    assert!(convert::supported_targets("md").contains(&"docx".to_string()));
    assert!(!convert::supported_targets("csv").contains(&"pptx".to_string()));
}
