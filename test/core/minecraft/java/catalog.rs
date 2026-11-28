use super::release_order;

#[test]
fn jre_releases_sort_by_patch_before_build_number() {
    assert!(release_order("21.0.13+9-LTS") > release_order("21+35-LTS"));
    assert!(release_order("21.0.13.1+2-LTS") > release_order("21.0.13+9-LTS"));
    assert!(release_order("8u482+8") > release_order("1.8.0_472-b42"));
}
