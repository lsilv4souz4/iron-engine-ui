//! The app changes the image rule the way it changes the link rule: a
//! scheme it allows comes out, and the data types are its choice too.
use iron_text::{markdown_to_html, ContentPolicy, RichText};

#[test]
fn app_allowed_image_scheme_comes_out() {
    let policy = ContentPolicy::default().allow_image_scheme("file");
    assert!(policy.allows_image("file:///c:/pic.png"));
    assert!(!ContentPolicy::default().allows_image("file:///c:/pic.png"));
    let md = "![a](file:///c:/pic.png)";
    let out = iron_text::markdown_to_html_with_policy(md, &policy);
    assert!(out.contains("src=\"file:///c:/pic.png\""), "{out}");
    let rich = RichText::from_markdown_with_policy(md, &policy).to_html_with_policy(&policy);
    assert!(rich.contains("src=\"file:///c:/pic.png\""), "{rich}");
}

#[test]
fn app_can_restrict_the_image_list_and_data_types() {
    let policy = ContentPolicy::default()
        .with_image_schemes(["https"])
        .with_relative_images(false)
        .with_image_data_types(["image/png"]);
    assert!(!policy.allows_image("http://a/b.png"));
    assert!(!policy.allows_image("pic.png"));
    assert!(policy.allows_image("data:image/png;base64,AAAA"));
    assert!(!policy.allows_image("data:image/jpeg;base64,AAAA"));
    assert_eq!(policy.image_schemes(), ["https"]);
    assert!(!policy.relative_images());
    assert_eq!(policy.image_data_types(), ["image/png"]);
    let default_out = markdown_to_html("![a](data:image/svg+xml;base64,AAAA)");
    assert!(!default_out.contains("src="), "{default_out}");
}

#[test]
fn app_can_allow_a_data_type_it_chooses() {
    let policy = ContentPolicy::default().allow_image_data_type("image/avif");
    assert!(policy.allows_image("data:image/avif;base64,AAAA"));
    assert!(!ContentPolicy::default().allows_image("data:image/avif;base64,AAAA"));
}
