//! JPEG/PNG 内嵌 XMP 提取与图片报告测试。

use super::*;

#[test]
fn jpeg_app1_xmp_is_parsed_after_skipping_other_segments() {
    let xmp = image_xmp("Adobe Photoshop 25.1", r"..\raw\source%20photo.psd");
    let xmp_payload = jpeg_xmp_payload(&xmp);
    let exif_payload = b"Exif\0\0MM\0*\0\0\0\x08\0\0";
    let data = jpeg_with_payloads(
        &[
            (0xE0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0"),
            (0xE1, exif_payload),
            (0xE1, &xmp_payload),
        ],
        true,
    );
    let report = analyze(r"C:\Proj\photos\out.jpg", &data);
    assert_eq!(report.format, "JPG · XMP");
    assert_eq!(report.note, "");
    assert!(!report.incomplete);
    assert_eq!(report.tools, vec!["Adobe Photoshop 25.1"]);
    assert_eq!(
        report.references,
        vec![ReferenceHint {
            path: r"C:\Proj\raw\source photo.psd".to_string(),
            document: "xmp.did:IMG-BASE-0001".to_string(),
            instance: String::new(),
            reference_type: "版本来源".to_string(),
            field: "XMP · DerivedFrom".to_string(),
            absolute: false,
        }]
    );

    // .jpeg 与 .jpg 同样按 JPG · XMP 报告
    let jpeg_report = analyze(r"C:\Proj\photos\out.jpeg", &data);
    assert_eq!(jpeg_report.format, "JPG · XMP");
    assert_eq!(jpeg_report.references, report.references);
}

#[test]
fn png_itxt_xmp_is_parsed_and_compressed_chunks_are_skipped() {
    let xmp = image_xmp("GIMP 2.99", r"C:\Raw\source.png");
    let data = png_with_xmp(&xmp, true);
    let report = analyze(r"C:\Proj\photos\out.png", &data);
    assert_eq!(report.format, "PNG · XMP");
    assert_eq!(report.note, "");
    assert!(!report.incomplete);
    assert_eq!(report.tools, vec!["GIMP 2.99"]);
    assert_eq!(
        report.references,
        vec![ReferenceHint {
            path: r"C:\Raw\source.png".to_string(),
            document: "xmp.did:IMG-BASE-0001".to_string(),
            instance: String::new(),
            reference_type: "版本来源".to_string(),
            field: "XMP · DerivedFrom".to_string(),
            absolute: true,
        }]
    );
}

#[test]
fn images_without_usable_xmp_return_note_report() {
    // 合法 JPEG 但没有 APP1 XMP
    let jpeg = jpeg_with_payloads(&[(0xE0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0")], true);
    for bad in [
        &jpeg[..],
        &b""[..],
        &[0xFF][..],
        &[0xFF, 0xD8][..],
        &[0xFF, 0xD8, 0xFF, 0xE1, 0x00, 0x10, b'x'][..],
        &[0x00, 0x00, 0x00, 0x00][..],
        &[0xFF, 0xD8, 0xFF, 0xE1, 0x00, 0x01, 0xFF, 0xD9][..],
    ] {
        let report = analyze(r"C:\Proj\photos\plain.jpg", bad);
        assert_eq!(report.format, "JPG · XMP");
        assert_eq!(report.note, NO_XMP);
        assert!(report.references.is_empty() && report.tools.is_empty());
        assert!(!report.incomplete && !report.truncated);
    }

    let xmp = image_xmp("T", "a.png");

    // PNG：只有压缩的 iTXt（flag=1）→ 跳过，无可用 XMP
    let mut compressed_only = png_header();
    compressed_only.extend_from_slice(&png_chunk(b"iTXt", &itxt_payload(1, &xmp)));
    compressed_only.extend_from_slice(&png_chunk(b"IEND", &[]));
    let report = analyze(r"C:\Proj\photos\plain.png", &compressed_only);
    assert_eq!(report.format, "PNG · XMP");
    assert_eq!(report.note, NO_XMP);
    assert!(report.references.is_empty() && report.tools.is_empty());

    // 错误签名
    let mut wrong_signature = compressed_only.clone();
    wrong_signature[1] = b'X';
    assert_eq!(
        analyze(r"C:\Proj\photos\plain.png", &wrong_signature).note,
        NO_XMP
    );

    // 截断的 PNG chunk（长度超过剩余字节）
    let png_with = png_with_xmp(&xmp, false);
    let truncated_png = &png_with[..20];
    assert_eq!(
        analyze(r"C:\Proj\photos\plain.png", truncated_png).note,
        NO_XMP
    );
    // 截断的 iTXt 负载（缺 NUL 结尾）→ 安全跳过，无可用 XMP
    let mut broken_text = png_header();
    let mut bad_itxt = b"XML:com.adobe.xmp\0".to_vec();
    bad_itxt.extend_from_slice(&[0, 0]);
    bad_itxt.extend_from_slice(b"en");
    broken_text.extend_from_slice(&png_chunk(b"iTXt", &bad_itxt));
    broken_text.extend_from_slice(&png_chunk(b"IEND", &[]));
    assert_eq!(
        analyze(r"C:\Proj\photos\plain.png", &broken_text).note,
        NO_XMP
    );

    // 找到 XMP 段但 XML 损坏 → 损坏报告（不是“未读到”）
    let mut broken = png_header();
    broken.extend_from_slice(&png_chunk(
        b"iTXt",
        &itxt_payload(0, b"<x:xmpmeta><unclosed>"),
    ));
    broken.extend_from_slice(&png_chunk(b"IEND", &[]));
    let report = analyze(r"C:\Proj\photos\plain.png", &broken);
    assert_eq!(report.format, "PNG · XMP");
    assert_eq!(report.note, DAMAGED);
    assert!(report.references.is_empty() && report.tools.is_empty());
    assert!(!report.incomplete && !report.truncated);

    // JPEG 中找到 APP1 XMP 但 XML 损坏 → 损坏报告
    let broken_jpeg =
        jpeg_with_payloads(&[(0xE1, &jpeg_xmp_payload(b"<x:xmpmeta><unclosed>"))], true);
    let report = analyze(r"C:\Proj\photos\broken.jpg", &broken_jpeg);
    assert_eq!(report.format, "JPG · XMP");
    assert_eq!(report.note, DAMAGED);
    assert!(report.references.is_empty() && report.tools.is_empty());
}
