//! The link check: every address in `assets/catalog.json` and every PECL build of
//! `assets/pecl.json` must still download. Only a 404 or 410 counts as dead; other answers are
//! listed as not checked, since a server may refuse for a while.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use pendevo_core::builds::Arch;
use pendevo_core::catalog::ComponentKind;

use crate::catalog_doc::{self, CatalogDoc, describe};
use crate::json::Json;
use crate::net::{LinkState, Net};
use crate::pecl_list;
use crate::report::Report;

/// How many links are checked at the same time.
const WORKERS: usize = 8;

/// Where a link comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Owner {
    Catalog {
        kind: ComponentKind,
        version: String,
        arch: Arch,
    },
    Pecl {
        index: usize,
    },
}

/// One link to check.
#[derive(Debug, Clone)]
struct Link {
    owner: Owner,
    /// "PHP 7.3.33 (NTS x64 VC15)".
    label: String,
    url: String,
}

/// Checks every link and notes the dead ones; with `drop`, removes them (an entry left
/// without an address goes too).
///
/// * `net` - the network.
/// * `catalog` - `assets/catalog.json`.
/// * `pecl` - `assets/pecl.json`.
/// * `drop` - remove dead links.
/// * `report` - where dead links and removals go.
pub fn check(
    net: &Net,
    catalog: &mut CatalogDoc,
    pecl: &mut Json,
    drop: bool,
    report: &mut Report,
) {
    let mut links: Vec<Link> = Vec::new();
    for release in catalog.releases() {
        for url in &release.urls {
            links.push(Link {
                owner: Owner::Catalog {
                    kind: release.kind,
                    version: release.version.clone(),
                    arch: release.arch,
                },
                label: describe(&release),
                url: url.clone(),
            });
        }
    }
    for (index, label, url) in pecl_list::links(pecl) {
        links.push(Link {
            owner: Owner::Pecl { index },
            label,
            url,
        });
    }
    eprintln!("checking {} links", links.len());
    let states = check_all(net, &links);
    let mut dead: Vec<&Link> = Vec::new();
    for (link, state) in links.iter().zip(&states) {
        match state {
            LinkState::Alive => {}
            LinkState::Dead(status) => {
                report
                    .dead_links
                    .push(format!("{}: {} (HTTP {status})", link.label, link.url));
                dead.push(link);
            }
            LinkState::Unknown(message) => {
                report
                    .unchecked_links
                    .push(format!("{}: {} ({message})", link.label, link.url));
            }
        }
    }
    if drop {
        drop_links(catalog, pecl, &dead, report);
    }
}

/// Checks the links on a few threads at the same time.
fn check_all(net: &Net, links: &[Link]) -> Vec<LinkState> {
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<LinkState>>> = Mutex::new(vec![None; links.len()]);
    std::thread::scope(|scope| {
        for _ in 0..WORKERS {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::SeqCst);
                    let Some(link) = links.get(index) else {
                        break;
                    };
                    let state = net.link_state(&link.url);
                    if let Ok(mut results) = results.lock()
                        && let Some(slot) = results.get_mut(index)
                    {
                        *slot = Some(state);
                    }
                }
            });
        }
    });
    let results = results.into_inner().unwrap_or_default();
    results
        .into_iter()
        .map(|state| state.unwrap_or(LinkState::Unknown("not checked".to_owned())))
        .collect()
}

/// Removes dead links from the files.
fn drop_links(catalog: &mut CatalogDoc, pecl: &mut Json, dead: &[&Link], report: &mut Report) {
    let mut pecl_indexes: Vec<usize> = Vec::new();
    for link in dead {
        match &link.owner {
            Owner::Catalog {
                kind,
                version,
                arch,
            } => {
                let Some(index) = catalog.find(*kind, version, *arch) else {
                    continue;
                };
                let Ok(release) = catalog.release_at(index) else {
                    continue;
                };
                let left: Vec<String> = release
                    .urls
                    .iter()
                    .filter(|url| **url != link.url)
                    .cloned()
                    .collect();
                if left.is_empty() {
                    catalog.remove(index, "its download is gone", report);
                } else {
                    catalog.set_urls(index, &left);
                    report.changed(
                        catalog_doc::FILE,
                        format!("{}: dead link removed ({})", link.label, link.url),
                    );
                }
            }
            Owner::Pecl { index } => pecl_indexes.push(*index),
        }
    }
    pecl_indexes.sort_unstable();
    pecl_indexes.dedup();
    if let Some(builds) = pecl.get_mut("builds").and_then(Json::as_array_mut) {
        for index in pecl_indexes.into_iter().rev() {
            if index < builds.len() {
                builds.remove(index);
            }
        }
    }
    for link in dead {
        if matches!(link.owner, Owner::Pecl { .. }) {
            report.removed(
                pecl_list::FILE,
                format!("{} (its download is gone)", link.label),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dead_address_is_dropped_and_an_entry_without_any_goes() {
        let mut catalog = CatalogDoc::parse(crate::catalog_doc::tests::SMALL).unwrap();
        let mut index = catalog
            .find(ComponentKind::Nginx, "1.30.8", Arch::X64)
            .unwrap();
        catalog.set_urls(
            index,
            &[
                "https://nginx.org/download/nginx-1.30.8.zip".to_owned(),
                "https://example.org/nginx-1.30.8.zip".to_owned(),
            ],
        );
        index = catalog
            .find(ComponentKind::Nginx, "1.28.3", Arch::X64)
            .unwrap();
        let legacy = catalog.release_at(index).unwrap();
        let mut pecl = pecl_list::parse(include_str!("../../../assets/pecl.json")).unwrap();
        let pecl_count = pecl.get("builds").unwrap().as_array().unwrap().len();
        let dead = [
            Link {
                owner: Owner::Catalog {
                    kind: ComponentKind::Nginx,
                    version: "1.30.8".to_owned(),
                    arch: Arch::X64,
                },
                label: "Nginx 1.30.8 (stable)".to_owned(),
                url: "https://nginx.org/download/nginx-1.30.8.zip".to_owned(),
            },
            Link {
                owner: Owner::Catalog {
                    kind: ComponentKind::Nginx,
                    version: "1.28.3".to_owned(),
                    arch: Arch::X64,
                },
                label: describe(&legacy),
                url: legacy.urls[0].clone(),
            },
            Link {
                owner: Owner::Pecl { index: 0 },
                label: "PECL redis 6.3.0 for PHP 7.4".to_owned(),
                url: String::new(),
            },
        ];
        let dead: Vec<&Link> = dead.iter().collect();
        let mut report = Report::default();
        drop_links(&mut catalog, &mut pecl, &dead, &mut report);
        let stable = catalog
            .release_at(
                catalog
                    .find(ComponentKind::Nginx, "1.30.8", Arch::X64)
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(stable.urls, vec!["https://example.org/nginx-1.30.8.zip"]);
        assert!(
            catalog
                .find(ComponentKind::Nginx, "1.28.3", Arch::X64)
                .is_none()
        );
        assert_eq!(
            pecl.get("builds").unwrap().as_array().unwrap().len(),
            pecl_count - 1
        );
        assert_eq!(report.changes.len(), 3, "{:?}", report.changes);
    }
}
