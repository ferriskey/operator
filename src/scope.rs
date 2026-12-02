use std::env::{self, VarError};

use thiserror::Error;

use crate::cluster::is_dns_label;

pub const WATCH_NAMESPACES: &str = "WATCH_NAMESPACES";

#[derive(Debug, Error, PartialEq, Eq)]
pub enum InvalidScope {
    #[error("{WATCH_NAMESPACES} is not valid unicode")]
    NotUnicode,
    #[error("{WATCH_NAMESPACES} lists {0:?}, which is not a namespace name")]
    NotANamespace(String),
    #[error(
        "{WATCH_NAMESPACES} is {0:?} and lists no namespace; unset it to watch the whole cluster"
    )]
    NoNamespace(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchScope {
    Cluster,
    Namespaces(Vec<String>),
}

impl WatchScope {
    pub fn from_env() -> Result<Self, InvalidScope> {
        match env::var(WATCH_NAMESPACES) {
            Ok(value) => Self::parse(&value),
            Err(VarError::NotPresent) => Ok(Self::Cluster),
            Err(VarError::NotUnicode(_)) => Err(InvalidScope::NotUnicode),
        }
    }

    pub fn parse(value: &str) -> Result<Self, InvalidScope> {
        let mut namespaces: Vec<String> = Vec::new();
        for namespace in value
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
        {
            if !is_dns_label(namespace) {
                return Err(InvalidScope::NotANamespace(namespace.to_owned()));
            }
            if !namespaces.iter().any(|known| known == namespace) {
                namespaces.push(namespace.to_owned());
            }
        }
        if !namespaces.is_empty() {
            Ok(Self::Namespaces(namespaces))
        } else if value.is_empty() {
            Ok(Self::Cluster)
        } else {
            Err(InvalidScope::NoNamespace(value.to_owned()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn namespaces(names: &[&str]) -> WatchScope {
        WatchScope::Namespaces(names.iter().map(|name| (*name).to_owned()).collect())
    }

    #[test]
    fn an_empty_value_means_the_whole_cluster() {
        assert_eq!(WatchScope::parse(""), Ok(WatchScope::Cluster));
    }

    #[test]
    fn a_value_that_lists_no_namespace_never_widens_to_the_whole_cluster() {
        for value in [",", " , ", " , ,", " ", "\n"] {
            assert_eq!(
                WatchScope::parse(value),
                Err(InvalidScope::NoNamespace(value.to_owned())),
                "{value:?}"
            );
        }
    }

    #[test]
    fn a_name_that_is_not_a_dns_label_is_refused() {
        let too_long = "a".repeat(64);
        for value in [
            "Team_A",
            "-a",
            "a-",
            "a.b",
            "a b",
            "équipe",
            too_long.as_str(),
        ] {
            assert_eq!(
                WatchScope::parse(value),
                Err(InvalidScope::NotANamespace(value.to_owned())),
                "{value:?}"
            );
        }
    }

    #[test]
    fn a_comma_separated_list_names_the_watched_namespaces() {
        assert_eq!(
            WatchScope::parse("tenant-a, tenant-b,,tenant-c "),
            Ok(namespaces(&["tenant-a", "tenant-b", "tenant-c"]))
        );
    }

    #[test]
    fn a_namespace_listed_twice_is_watched_once() {
        assert_eq!(WatchScope::parse("a,b,a"), Ok(namespaces(&["a", "b"])));
    }
}
