//! XMP 解析测试：DerivedFrom、Ingredients、History、工具名与实体转义。

use super::*;

#[test]
fn xmp_extracts_derived_from_ingredients_history_and_tools() {
    let body = r#"
   <xmpMM:DerivedFrom stRef:filePath="..\source\base.psd" stRef:documentID="xmp.did:BASE-0001-AAAA" stRef:instanceID="xmp.iid:BASE-INST-0001"/>
   <xmpMM:Ingredients>
    <rdf:Bag>
     <rdf:li stRef:filePath="C:/Assets/tex%20one.png" stRef:documentID="xmp.did:ING-0001-AAAA" stRef:instanceID="xmp.iid:ING-INST-0001"/>
     <rdf:li rdf:parseType="Resource" stRef:filePath="file:///C:/Assets/tex%20two.png"/>
    </rdf:Bag>
   </xmpMM:Ingredients>
   <xmpMM:History>
    <rdf:Seq>
     <rdf:li stEvt:action="created" stEvt:softwareAgent="Adobe Photoshop 25.1"/>
     <rdf:li stEvt:action="saved" stEvt:softwareAgent="Adobe Camera Raw"/>
     <rdf:li stEvt:action="converted" stEvt:softwareAgent="Adobe Camera Raw"/>
     <rdf:li stEvt:action="deleted" stEvt:softwareAgent="Not A Tool"/>
     <rdf:li stEvt:action="edited" stEvt:softwareAgent="Affinity Photo"/>
    </rdf:Seq>
   </xmpMM:History>"#;
    let attrs = r#"xmp:CreatorTool="Adobe Photoshop 25.1" xmpMM:DocumentID="xmp.did:MAIN-0001-AAAA" xmpMM:InstanceID="xmp.iid:MAIN-INST-0001" xmpMM:OriginalDocumentID="xmp.did:ORIG-0001-AAAA""#;
    let data = wrap_xmp(attrs, body);
    let report = analyze(SRC_XMP, &data);
    assert_eq!(report.format, "XMP");
    assert_eq!(report.note, "");
    assert!(!report.incomplete);
    assert!(!report.truncated);
    assert_eq!(
        report.tools,
        vec!["Adobe Photoshop 25.1", "Adobe Camera Raw", "Affinity Photo"]
    );
    assert_eq!(report.references.len(), 4);

    // 来源标识与文档标识不同 → 第一条是空路径的“版本来源”线索
    let origin = &report.references[0];
    assert_eq!(origin.path, "");
    assert_eq!(origin.document, "xmp.did:ORIG-0001-AAAA");
    assert_eq!(origin.instance, "");
    assert_eq!(origin.reference_type, "版本来源");
    assert_eq!(origin.field, "XMP · OriginalDocumentID");
    assert!(!origin.absolute);

    let derived = &report.references[1];
    assert_eq!(derived.path, r"C:\Proj\source\base.psd");
    assert_eq!(derived.document, "xmp.did:BASE-0001-AAAA");
    assert_eq!(derived.instance, "xmp.iid:BASE-INST-0001");
    assert_eq!(derived.reference_type, "版本来源");
    assert_eq!(derived.field, "XMP · DerivedFrom");
    assert!(!derived.absolute);

    let ingredient = &report.references[2];
    assert_eq!(ingredient.path, r"C:\Assets\tex one.png");
    assert_eq!(ingredient.document, "xmp.did:ING-0001-AAAA");
    assert_eq!(ingredient.instance, "xmp.iid:ING-INST-0001");
    assert_eq!(ingredient.reference_type, "共同素材");
    assert_eq!(ingredient.field, "XMP · Ingredients");
    assert!(ingredient.absolute);

    let ingredient_two = &report.references[3];
    assert_eq!(ingredient_two.path, r"C:\Assets\tex two.png");
    assert_eq!(ingredient_two.document, "");
    assert_eq!(ingredient_two.instance, "");
    assert_eq!(ingredient_two.reference_type, "共同素材");
    assert_eq!(ingredient_two.field, "XMP · Ingredients");
    assert!(ingredient_two.absolute);
}

#[test]
fn xmp_supports_child_elements_and_nested_description_forms() {
    let body = r#"
   <xmp:CreatorTool>  Adobe Illustrator 29  </xmp:CreatorTool>
   <xmpMM:DocumentID>xmp.did:CHILD-0001-AAAA</xmpMM:DocumentID>
   <xmpMM:InstanceID>xmp.iid:CHILD-INST-0001</xmpMM:InstanceID>
   <xmpMM:OriginalDocumentID>xmp.did:CHILD-0001-AAAA</xmpMM:OriginalDocumentID>
   <xmpMM:DerivedFrom>
    <rdf:Description stRef:filePath="links/base.svg" stRef:documentID="xmp.did:BASE-0002-BBBB" stRef:instanceID="xmp.iid:BASE-INST-0002"/>
   </xmpMM:DerivedFrom>
   <xmpMM:Ingredients>
    <rdf:Bag>
     <rdf:li>
      <rdf:Description stRef:filePath="links/asset%20a.png" stRef:documentID="xmp.did:ASSET-0001-CCCC"/>
     </rdf:li>
     <rdf:li>
      <stRef:filePath>C:\ChildForm\asset b.png</stRef:filePath>
      <stRef:documentID>xmp.did:ASSET-0002-DDDD</stRef:documentID>
      <stRef:instanceID>xmp.iid:ASSET-INST-0002</stRef:instanceID>
     </rdf:li>
    </rdf:Bag>
   </xmpMM:Ingredients>
   <xmpMM:History>
    <rdf:Seq>
     <rdf:li>
      <stEvt:action>derived</stEvt:action>
      <stEvt:softwareAgent>Affinity Designer 2</stEvt:softwareAgent>
     </rdf:li>
    </rdf:Seq>
   </xmpMM:History>"#;
    let report = analyze(SRC_XMP, &wrap_xmp("", body));
    assert_eq!(report.note, "");
    assert_eq!(report.format, "XMP");
    assert!(!report.incomplete);
    // 来源标识与文档标识相同 → 不生成 OriginalDocumentID 线索
    assert_eq!(report.references.len(), 3);
    assert_eq!(
        report.tools,
        vec!["Adobe Illustrator 29", "Affinity Designer 2"]
    );

    let derived = &report.references[0];
    assert_eq!(derived.path, r"C:\Proj\work\links\base.svg");
    assert_eq!(derived.document, "xmp.did:BASE-0002-BBBB");
    assert_eq!(derived.instance, "xmp.iid:BASE-INST-0002");
    assert_eq!(derived.reference_type, "版本来源");
    assert_eq!(derived.field, "XMP · DerivedFrom");
    assert!(!derived.absolute);

    let nested = &report.references[1];
    assert_eq!(nested.path, r"C:\Proj\work\links\asset a.png");
    assert_eq!(nested.document, "xmp.did:ASSET-0001-CCCC");
    assert_eq!(nested.instance, "");
    assert_eq!(nested.reference_type, "共同素材");
    assert!(!nested.absolute);

    let child = &report.references[2];
    assert_eq!(child.path, r"C:\ChildForm\asset b.png");
    assert_eq!(child.document, "xmp.did:ASSET-0002-DDDD");
    assert_eq!(child.instance, "xmp.iid:ASSET-INST-0002");
    assert_eq!(child.reference_type, "共同素材");
    assert!(child.absolute);
}

#[test]
fn xmp_matches_local_names_across_prefixes_and_decodes_entities() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<p:meta xmlns:p="adobe:ns:meta/">
 <q:RDF xmlns:q="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <q:Description q:about="" xmlns:z="http://ns.adobe.com/xap/1.0/" xmlns:m="http://ns.adobe.com/xap/1.0/mm/" xmlns:r="http://ns.adobe.com/xap/1.0/sType/ResourceRef#" xmlns:v="http://ns.adobe.com/xap/1.0/sType/ResourceEvent#" z:CreatorTool="Paint &amp; Pixel 1.0" m:DocumentID="xmp.did:PFX-0001-AAAA" m:OriginalDocumentID="xmp.did:PFX-ORIG-0002">
   <m:DerivedFrom r:filePath="C:\A &amp; B\base.psd" r:documentID="xmp.did:PFX-BASE-0003"/>
   <m:Ingredients><q:Bag><q:li r:filePath="&#67;:\A&#38;B\tex.png"/></q:Bag></m:Ingredients>
   <m:History><q:Seq><q:li v:action="saved" v:softwareAgent="Paint &amp; Pixel 1.0"/></q:Seq></m:History>
  </q:Description>
 </q:RDF>
</p:meta>"#;
    let report = analyze(SRC_XMP, xml.as_bytes());
    assert_eq!(report.note, "");
    assert_eq!(report.format, "XMP");
    assert!(!report.incomplete);
    assert_eq!(report.tools, vec!["Paint & Pixel 1.0"]);
    assert_eq!(report.references.len(), 3);
    assert_eq!(report.references[0].field, "XMP · OriginalDocumentID");
    assert_eq!(report.references[0].document, "xmp.did:PFX-ORIG-0002");

    let derived = &report.references[1];
    assert_eq!(derived.path, r"C:\A & B\base.psd");
    assert_eq!(derived.document, "xmp.did:PFX-BASE-0003");
    assert_eq!(derived.reference_type, "版本来源");
    assert!(derived.absolute);

    let ingredient = &report.references[2];
    assert_eq!(ingredient.path, r"C:\A&B\tex.png");
    assert_eq!(ingredient.reference_type, "共同素材");
    assert_eq!(ingredient.field, "XMP · Ingredients");
    assert!(ingredient.absolute);
}

#[test]
fn xmp_malformed_doctype_and_unknown_entity_return_damaged_report() {
    // 截断的 XMP（已先收集到一部分内容也整体按损坏报告，不保留半成品）
    let truncated = wrap_xmp(
        "",
        r#"<xmp:CreatorTool>Broken Tool</xmp:CreatorTool><xmpMM:DerivedFrom stRef:filePath="a.psd""#,
    );
    let report = analyze(SRC_XMP, &truncated);
    assert_eq!(report.format, "XMP");
    assert_eq!(report.note, DAMAGED);
    assert!(report.references.is_empty() && report.tools.is_empty());
    assert!(!report.incomplete && !report.truncated);

    // DTD / 外部实体声明：拒绝，不解析、不展开
    let doctype = r#"<?xml version="1.0"?><!DOCTYPE x [<!ENTITY e SYSTEM "file:///C:/Windows/win.ini">]><x:xmpmeta xmlns:x="adobe:ns:meta/"><x:note>&e;</x:note></x:xmpmeta>"#;
    assert_eq!(analyze(SRC_XMP, doctype.as_bytes()).note, DAMAGED);

    // 未定义实体
    let unknown = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><x:note>&unknown;</x:note></x:xmpmeta>"#;
    assert_eq!(analyze(SRC_XMP, unknown.as_bytes()).note, DAMAGED);

    // 非 UTF-8（UTF-16 BOM 等）按损坏处理
    assert_eq!(analyze(SRC_XMP, &[0xFF, 0xFE, 0x00, 0x41]).note, DAMAGED);

    // 合法 XML 但没有 RDF → 正常空报告，不是损坏
    let empty = analyze(
        SRC_XMP,
        br#"<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="none"/>"#,
    );
    assert_eq!(empty.format, "XMP");
    assert_eq!(empty.note, "");
    assert!(empty.references.is_empty() && empty.tools.is_empty());
    assert!(!empty.incomplete && !empty.truncated);
}
