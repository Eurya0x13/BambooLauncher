use super::*;

#[test]
fn back_from_log_preview_keeps_the_record_until_the_next_press() {
    let mut page = HistoryPage::default();
    let id = Uuid::new_v4();
    page.select_record(id);
    page.preview = Some(Preview {
        path: PathBuf::from(GAME_LOG),
        content: None,
        scroll: ScrollHandle::new(),
    });

    assert!(page.pop_subview());
    assert!(page.preview.is_none());
    assert_eq!(page.selected, Some(id));
    assert!(page.pop_subview());
    assert!(page.selected.is_none());
    assert!(!page.pop_subview());
}
