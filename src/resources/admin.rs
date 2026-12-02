use std::collections::BTreeMap;

use k8s_openapi::{ByteString, api::core::v1::Secret};
use rand::{Rng, seq::IndexedRandom};

use super::{Component, metadata};
use crate::cluster::Cluster;

pub const PASSWORD_KEY: &str = "password";

const PASSWORD_LENGTH: usize = 32;
const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";

pub struct AdminPassword(String);

impl AdminPassword {
    pub fn generate<R: Rng + ?Sized>(rng: &mut R) -> Self {
        loop {
            let candidate: Vec<u8> = (0..PASSWORD_LENGTH)
                .filter_map(|_| ALPHABET.choose(rng).copied())
                .collect();
            let mixes_classes = candidate.iter().any(u8::is_ascii_lowercase)
                && candidate.iter().any(u8::is_ascii_uppercase)
                && candidate.iter().any(u8::is_ascii_digit);
            if candidate.len() == PASSWORD_LENGTH && mixes_classes {
                return Self(String::from_utf8_lossy(&candidate).into_owned());
            }
        }
    }
}

pub fn secret(cluster: &Cluster<'_>, password: &AdminPassword) -> Secret {
    Secret {
        metadata: metadata(cluster, cluster.admin_secret_name(), Component::Admin),
        data: Some(BTreeMap::from([(
            PASSWORD_KEY.to_owned(),
            ByteString(password.0.as_bytes().to_vec()),
        )])),
        ..Secret::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cluster::fixtures;

    #[test]
    fn a_generated_password_is_long_and_mixes_character_classes() {
        let mut rng = rand::rng();
        for _ in 0..200 {
            let AdminPassword(password) = AdminPassword::generate(&mut rng);
            assert_eq!(password.len(), PASSWORD_LENGTH);
            assert!(password.bytes().any(|byte| byte.is_ascii_lowercase()));
            assert!(password.bytes().any(|byte| byte.is_ascii_uppercase()));
            assert!(password.bytes().any(|byte| byte.is_ascii_digit()));
        }
    }

    #[test]
    fn two_generated_passwords_differ() {
        let mut rng = rand::rng();
        let AdminPassword(first) = AdminPassword::generate(&mut rng);
        let AdminPassword(second) = AdminPassword::generate(&mut rng);
        assert_ne!(first, second);
    }

    #[test]
    fn the_secret_carries_the_password_under_the_key_the_api_reads() {
        let resource = fixtures::resource("main", "0.11.0");
        let cluster = Cluster::try_from(&resource).unwrap();
        let password = AdminPassword("s3cretValue".to_owned());

        let secret = secret(&cluster, &password);

        assert_eq!(secret.metadata.name.as_deref(), Some("main-admin"));
        assert_eq!(
            secret.data.unwrap()[PASSWORD_KEY],
            ByteString(b"s3cretValue".to_vec())
        );
    }
}
