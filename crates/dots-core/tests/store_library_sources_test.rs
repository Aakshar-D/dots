//! The source rows of Library items added from a repository (add from GitHub spec section 10).

mod common;

use std::collections::BTreeMap;

use common::temp_store;
use dots_core::library::{LibraryConfig, McpServerConfig};
use dots_core::store::{ItemSource, Store};

fn server(command: &str) -> LibraryConfig {
    LibraryConfig::McpServer(McpServerConfig::Stdio {
        command: command.into(),
        args: Vec::new(),
        cwd: None,
        env: BTreeMap::new(),
    })
}

async fn item(store: &Store, name: &str) -> String {
    store
        .add_library_item(name, &server(name), None)
        .await
        .unwrap()
        .id
}

fn row(item_id: &str, copy: &str) -> ItemSource {
    ItemSource {
        item_id: item_id.into(),
        source: "https://github.com/acme/house-tools".into(),
        item_key: "plugin:tools".into(),
        commit: "1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d".into(),
        folder: "tools".into(),
        ref_name: Some("main".into()),
        copy_path: copy.into(),
        report: "{\"warnings\":[]}".into(),
        added_at: "2026-12-11T10:00:00.000Z".into(),
    }
}

#[tokio::test]
async fn a_row_round_trips_and_is_replaced_by_item() {
    let (_d, store) = temp_store().await;
    let id = item(&store, "one").await;
    assert_eq!(store.library_source(&id).await.unwrap(), None);
    let first = row(&id, "C:/data/fetched/a");
    store.put_library_source(&first).await.unwrap();
    assert_eq!(store.library_source(&id).await.unwrap(), Some(first));
    let mut second = row(&id, "C:/data/fetched/b");
    second.ref_name = None;
    second.folder = String::new();
    store.put_library_source(&second).await.unwrap();
    assert_eq!(
        store.library_source(&id).await.unwrap(),
        Some(second.clone())
    );
    assert_eq!(store.library_sources().await.unwrap(), vec![second]);
}

#[tokio::test]
async fn removing_the_item_removes_its_row() {
    let (_d, store) = temp_store().await;
    let id = item(&store, "one").await;
    store
        .put_library_source(&row(&id, "C:/data/fetched/a"))
        .await
        .unwrap();
    store.remove_library_item(&id).await.unwrap();
    assert_eq!(store.library_source(&id).await.unwrap(), None);
    assert!(store.library_sources().await.unwrap().is_empty());
}

#[tokio::test]
async fn rows_of_one_copy_are_found_together() {
    let (_d, store) = temp_store().await;
    let a = item(&store, "a").await;
    let b = item(&store, "b").await;
    let c = item(&store, "c").await;
    store.put_library_source(&row(&a, "X/one")).await.unwrap();
    store.put_library_source(&row(&b, "X/one")).await.unwrap();
    store.put_library_source(&row(&c, "X/two")).await.unwrap();
    let found: Vec<String> = store
        .library_sources_of_copy("X/one")
        .await
        .unwrap()
        .into_iter()
        .map(|r| r.item_id)
        .collect();
    let mut want = vec![a, b];
    want.sort();
    assert_eq!(found, want);
    // Compared as stored: another spelling of the path is another copy.
    assert!(store
        .library_sources_of_copy("x/one")
        .await
        .unwrap()
        .is_empty());
    assert_eq!(store.library_sources().await.unwrap().len(), 3);
}
