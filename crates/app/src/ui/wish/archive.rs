use anyhow::{Context as _, Result};
pub(crate) use ninix_core::beyond::*;
use ninix_storage::Database;

#[derive(Default)]
pub(super) struct Store {
    pub accounts: Vec<Archive>,
}

impl Store {
    pub(super) fn load(db: &Database) -> Result<Self> {
        Ok(Self {
            accounts: db.beyond().context("读取本地颂愿记录失败")?,
        })
    }
}
