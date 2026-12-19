/// 另存为 / 格式转换边界测试（测试工程师 Tess 交付）
///
/// 覆盖任务书要求：各格式转换正确性 + 边界（空文档、特殊字符、图片/链接）。
/// 只测，不改实现：全部走 `mdview_lib::convert` 的公开 API（lib.rs:3 `pub mod convert;`），
/// 与既有 `tests/diag_office.rs` 同一集成测试模式。
///
/// 对照 success_criteria 的用例映射见 `.agent-runs/2026-12-09/task-saveas/tess-report.md`。

use mdview_lib::convert::{convert, format_ext, normalize_format, supported_targets};

// ---------------------------------------------------------------- 辅助

/// 转换成功断言：返回 UTF-8 文本（仅用于文本类目标）。
fn convert_text(input: &[u8], from: &str, to: &str) -> String {
    let out = match convert(input, from, to) {
        Ok(o) => o,
        Err(e) => panic!("{from} -> {to} 失败: {e}"),
    };
    String::from_utf8(out.data)
        .unwrap_or_else(|_| panic!("{from} -> {to} 产物不是合法 UTF-8"))
}

/// 转换成功断言：二进制目标必须是合法 zip（Office 家族）。
fn convert_zip(input: &[u8], from: &str, to: &str) {
    let out = match convert(input, from, to) {
        Ok(o) => o,
        Err(e) => panic!("{from} -> {to} 失败: {e}"),
    };
    assert!(out.data.starts_with(b"PK"), "{from} -> {to} 产物不是 zip（PK 魔数缺失）");
    assert!(out.data.len() > 100, "{from} -> {to} 产物异常小（{}B）", out.data.len());
}

// ================================================================ 1. 各格式转换正确性（正常路径）

#[test]
fn md_to_txt_preserves_content_drops_markers() {
    let md = "# 标题\n\n正文 **粗体** `代码` 与 ~~删~~\n\n- 项一\n- 项二\n".as_bytes();
    let t = convert_text(md, "md", "txt");
    for piece in ["标题", "粗体", "代码", "删", "项一", "项二"] {
        assert!(t.contains(piece), "缺 {piece}:\n{t}");
    }
    assert!(!t.contains("**") && !t.contains("~~") && !t.contains("```"), "标记未剥净:\n{t}");
}

#[test]
fn md_to_html_standalone_doc_with_images_links() {
    let md = "# 标题\n\n![图](https://cdn.example.com/a/b.png)\n\n[链接](https://example.com/x)\n\n| a | b |\n|---|---|\n| 1 | 2 |\n".as_bytes();
    let html = convert_text(md, "md", "html");
    assert!(html.starts_with("<!DOCTYPE html>"), "独立 HTML 文档须带 doctype");
    assert!(html.contains("<h1>标题</h1>"));
    assert!(html.contains("<table>"));
    // 图片/链接须原样保留（URL 大小写不破坏）
    assert!(html.contains("https://cdn.example.com/a/b.png"), "{html}");
    assert!(html.contains("https://example.com/x"), "{html}");
}

#[test]
fn md_to_csv_table_fields_and_escaping() {
    // md→csv 不在矩阵内（mod.rs:22-24 文档：md 目标无 csv），
    // 转换函数本身经 text 模块公开 API 直接测（另存为跨格式若开放 csv 目标即复用此函数）
    let csv = mdview_lib::convert::text::md_to_csv("| 名称 | 备注 |\n|---|---|\n| Alice | x,y \"q\" |\n| Bob | 纯文本 |\n");
    // 分隔行不得混入数据
    assert!(!csv.contains("---"), "{csv}");
    // 含逗号/引号的字段必须双引号包裹且内部引号翻倍
    let line = csv.lines().find(|l| l.contains("Alice")).expect("缺 Alice 行");
    assert!(line.contains("\"x,y \"\"q\"\"\""), "CSV 转义错误: {line}");
    let bob = csv.lines().find(|l| l.contains("Bob")).expect("缺 Bob 行");
    assert!(!bob.starts_with('"'), "普通字段不应加引号: {bob}");
}

#[test]
fn md_to_office_family_produce_valid_zips() {
    let md = "# 标题\n\n| a | b |\n|---|---|\n| 1 | 2 |\n".as_bytes();
    convert_zip(md, "md", "docx");
    convert_zip(md, "md", "xlsx");
    convert_zip(md, "md", "pptx");
}

#[test]
fn same_format_passthrough_byte_identical() {
    // 「另存为」同格式分支的语义基线：from == to 时产物 = 原输入（App.vue saveAsSameFormat 依赖）
    let md = "# 原样\n\n带 **格式** 的 md\n".as_bytes();
    let out = match convert(md, "md", "md") {
        Ok(o) => o,
        Err(e) => panic!("同格式转换不应报错: {e}"),
    };
    assert!(out.is_text);
    assert_eq!(&out.data[..], &md[..], "同格式须字节级透传");

    let raw: &[u8] = b"PK\x03\x04fakezip";
    let out = match convert(raw, "docx", "docx") {
        Ok(o) => o,
        Err(e) => panic!("docx 同格式不应报错: {e}"),
    };
    assert!(!out.is_text);
    assert_eq!(&out.data[..], &raw[..]);
}

#[test]
fn html_to_md_links_images_and_entities() {
    let html = "<h1>标题</h1><p>文字 &amp; 符号 <a href=\"https://Cdn.Example.com/AbCd\">大</a></p>\
<img src=\"我的 图片（EP）.assets/i-01.jpg\" alt=\"图\"/><p><a href=\"#sec1\">锚点</a></p>".as_bytes();
    let md = convert_text(html, "html", "md");
    assert!(md.contains("# 标题"), "{md}");
    assert!(md.contains("& 符号"), "实体未解码: {md}");
    // 远程 URL 大小写保持（防盗链 CDN）
    assert!(md.contains("[大](https://Cdn.Example.com/AbCd)"), "URL 大小写被破坏: {md}");
    // 本地含空格/全角括号路径须百分号编码（CommonMark 裸目标遇空格截断）
    assert!(md.contains("![图](我的%20图片（EP）.assets/i-01.jpg)"), "空格未编码: {md}");
    // 锚点 href（#xxx）经 replace_anchors 设计为纯文本（text.rs：href 空或 # 开头时不留链接）
    assert!(md.contains("锚点"), "锚点文本丢失: {md}");
}

#[test]
fn csv_to_md_and_xlsx() {
    let csv = "name,note\nAlice,\"x,y\"\nBob,\"a\"\"b\"\n".as_bytes();
    let md = convert_text(csv, "csv", "md");
    assert!(md.contains("| name | note |"), "表头行: {md}");
    assert!(md.contains("x,y"), "引号内逗号须保留: {md}");
    assert!(md.contains("a\"b"), "双引号转义还原: {md}");
    convert_zip(csv, "csv", "xlsx");
}

#[test]
fn docx_source_roundtrip_through_md() {
    // 用 md_to_docx 产物作 docx 源，验证 docx 源侧读回不丢内容
    let src_docx = match mdview_lib::office::md_to_docx("# 标题\n\n正文行") {
        Ok(b) => b,
        Err(e) => panic!("md_to_docx 失败: {e}"),
    };
    let back = convert_text(&src_docx, "docx", "md");
    assert!(back.contains("标题") && back.contains("正文行"), "{back}");

    let txt = convert_text(&src_docx, "docx", "txt");
    assert!(txt.contains("标题"), "{txt}");
    convert_zip(&src_docx, "docx", "xlsx");
    convert_zip(&src_docx, "docx", "pptx");
}

// ================================================================ 2. 边界：空文档

#[test]
fn empty_md_to_all_targets_no_panic_no_error() {
    let empty: &[u8] = b"";
    // 文本类：允许空产物，但不得报错（矩阵内 md 目标：txt/html；csv 函数另测）
    for to in ["txt", "html"] {
        let out = match convert(empty, "md", to) {
            Ok(o) => o,
            Err(e) => panic!("空文档 md -> {to} 报错: {e}"),
        };
        assert!(out.is_text, "{to} 应标记为文本产物");
        let s = String::from_utf8_lossy(&out.data);
        // html 空文档仍须是合法独立文档骨架（可双击打开）
        if to == "html" {
            assert!(s.contains("<!DOCTYPE html>") && s.contains("<body>"), "{s}");
        } else {
            assert!(s.trim().is_empty() || s.trim() == "---", "空 md -> {to} 产物意外: {s}");
        }
    }
    // Office 家族：空文档也须产出合法 zip（OOXML 打包器空内容不崩）
    for to in ["docx", "xlsx", "pptx"] {
        let out = match convert(empty, "md", to) {
            Ok(o) => o,
            Err(e) => panic!("空文档 md -> {to} 报错: {e}"),
        };
        assert!(out.data.starts_with(b"PK"), "空文档 {to} 非 zip");
    }
    // md→csv 函数直接测（不在矩阵内，见 md_to_csv_table_fields_and_escaping 注释）
    assert_eq!(mdview_lib::convert::text::md_to_csv(""), "", "空 md 的 csv 产物应为空串");
}

#[test]
fn empty_sources_to_md() {
    // 各空源 -> md 不得 panic（from_utf8_lossy 路径 + 空表/空 html）
    let cases: &[(&str, &[u8])] = &[
        ("html", b""),
        ("csv", b""),
        ("txt", "   \n\n  ".as_bytes()),
    ];
    for (from, input) in cases {
        let out = match convert(input, from, "md") {
            Ok(o) => o,
            Err(e) => panic!("空 {from} -> md 报错: {e}"),
        };
        assert!(out.is_text);
    }
}

#[test]
fn whitespace_only_md_to_txt() {
    let out = convert_text("   \n\n  \n".as_bytes(), "md", "txt");
    assert!(out.trim().is_empty(), "纯空白 md 的 txt 产物应近似空: {out:?}");
}

// ================================================================ 3. 边界：特殊字符

#[test]
fn special_chars_md_to_txt_no_marker_leak() {
    // 合法成对标记须剥净；不成对碎片（如孤 `~~~`）是字面文本，按 CommonMark 原样保留
    let md = "反引号 `a` 与 **粗体** ~~删除~~ 以及 | 竖线 # 号 与 @ 符号 é 中文全角＃ ％\n".as_bytes();
    let t = convert_text(md, "md", "txt");
    assert!(!t.contains("**") && !t.contains("~~"), "成对标记未剥净: {t}");
    assert!(t.contains("反引号") && t.contains("中文全角＃") && t.contains("删除"), "内容丢失: {t}");
}

#[test]
fn special_chars_html_entities_and_tags() {
    let html = "<p>a &lt; b &amp; c &gt; d &quot;e&quot;</p><p>&#x4e2d;&#25991; &#8212; &mdash;</p>".as_bytes();
    let md = convert_text(html, "html", "md");
    assert!(md.contains("a < b & c > d"), "实体解码错误: {md}");
    // 数字实体（十进制/十六进制）须还原为原字符
    assert!(md.contains("中文"), "数字实体未解码: {md}");
}

#[test]
fn special_chars_table_cells_pipe_and_entities_escaped() {
    let html = "<table><tr><th>列</th></tr><tr><td>a | b</td></tr><tr><td>x&amp;y</td></tr></table>".as_bytes();
    let md = convert_text(html, "html", "md");
    assert!(md.contains("a \\| b"), "单元格裸 | 未转义（会撑破 GFM 列）: {md}");
    assert!(md.contains("x&y"), "实体未解: {md}");
}

#[test]
fn special_chars_utf8_multibyte_not_mangled() {
    let md = "emoji 😀 与中文标题、Cyrillic — Ж, 全角标点！？\n".as_bytes();
    for to in ["txt", "html"] {
        let out = match convert(md, "md", to) {
            Ok(o) => o,
            Err(e) => panic!("转换失败: {e}"),
        };
        let s = String::from_utf8(out.data).expect("产物非 UTF-8（多字节被截断）");
        assert!(s.contains("😀") && s.contains("Ж"), "多字节字符损坏（{to}）");
    }
}

#[test]
fn invalid_utf8_source_does_not_panic() {
    // from_utf8_lossy 路径：非法字节须替换而非 panic（读侧契约）
    let out = match convert(b"\xff\xfe\x00garbage".as_slice(), "txt", "md") {
        Ok(o) => o,
        Err(e) => panic!("非法 UTF-8 不应报错: {e}"),
    };
    assert!(out.is_text);
}

// ================================================================ 4. 边界：图片 / 链接

#[test]
fn image_link_edge_cases() {
    let html = "<p>前<img src=\"\" alt=\"空 src 图\">后</p><p><img src=\"/本地/i.png\"/></p>".as_bytes();
    let md = convert_text(html, "html", "md");
    // 空 src：只留 alt 文本，不得产生 `![alt]()` 空目标
    assert!(md.contains("空 src 图") && !md.contains("![空 src 图]()"), "{md}");
    // 无 alt 的本地图片：`![](src)` 形式保留目标
    assert!(md.contains("![](/本地/i.png)"), "图片未映射: {md}");
}

#[test]
fn md_image_local_path_rendered_when_destination_valid() {
    // 合法相对路径（无空格）须渲染为 <img>，断链即另存为 HTML 丢图
    let html = convert_text("![图](imgs/a.png)\n".as_bytes(), "md", "html");
    assert!(html.contains("<img") && html.contains("imgs/a.png"), "本地图片未渲染: {html}");
    // 已知边界（CommonMark 规范）：带裸空格的链接目标不合法 → 图片源以文本展示。
    // 这正是 html→md 链路 md_link_dest 做百分号编码的原因（text.rs 头注）；此处锁定该行为，不算实现 bug。
    let html2 = convert_text("![图](a b.png)\n".as_bytes(), "md", "html");
    assert!(html2.contains("![图](a b.png)"), "裸空格目标应按文本展示: {html2}");
}

#[test]
fn link_dest_percent_encoding_rules() {
    // 经 html 源验证 md_link_dest 契约（text.rs）：
    // 本地相对路径编码空格/括号，带 scheme 的远程 URL 保持原样
    let html = "<a href=\"路径 带 (空格).md\">本</a> <a href=\"https://x.dev/Ab/1\">远</a>".as_bytes();
    let md = convert_text(html, "html", "md");
    assert!(
        md.contains("[本](路径%20带%20(空格).md)") || md.contains("[本](路径%20带%20%28空格%29.md)"),
        "本地路径空格未编码: {md}"
    );
    assert!(md.contains("[远](https://x.dev/Ab/1)"), "远程 URL 不应被编码: {md}");
}

// ================================================================ 5. 异常分支：拒绝语义（另存为候选必须可信）

#[test]
fn pdf_target_rejected_with_explicit_error() {
    // 后端必须显式拒绝 pdf 目标（前端所见即所得路径接管），而不是静默产出坏文件
    let res = convert(b"# x", "md", "pdf");
    let err = match res {
        Err(e) => e,
        Ok(_) => panic!("md -> pdf 必须被后端拒绝"),
    };
    assert!(err.contains("前端"), "拒绝信息未指明前端接管: {err}");
}

#[test]
fn unsupported_pairs_rejected() {
    for (from, to) in [("csv", "pptx"), ("pptx", "csv"), ("pdf", "md"), ("exe", "md"), ("md", "exe")] {
        assert!(
            convert(b"x", from, to).is_err(),
            "{from} -> {to} 应在矩阵外被拒绝"
        );
    }
}

#[test]
fn supported_targets_matrix_shapes() {
    assert_eq!(supported_targets("md"), vec!["txt", "html", "docx", "xlsx", "pptx", "pdf"]);
    assert_eq!(supported_targets("html"), vec!["md", "txt"]);
    assert_eq!(supported_targets("csv"), vec!["md", "xlsx"]);
    assert!(supported_targets("nope").is_empty(), "未知源格式须返回空候选");
    // 候选不得包含源自身（「另存为」浮层靠前端补「同格式」项，见 ConvertMenu saveAs prop）
    for from in ["md", "txt", "html", "csv", "docx", "xlsx", "pptx"] {
        let self_ext = format_ext(normalize_format(from).unwrap());
        assert!(
            !supported_targets(from).iter().any(|t| t == self_ext),
            "{from} 的候选里混进了自身"
        );
    }
}
