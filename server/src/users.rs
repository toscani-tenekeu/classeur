//! The server's users and groups, from getent (which also sees LDAP or SSSD) or /etc/passwd and /etc/group.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::sys;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Account {
    pub name: String,
    pub id: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct Accounts {
    pub users: Vec<Account>,
    pub groups: Vec<Account>,
}

static CACHE: Mutex<Option<(Instant, Accounts)>> = Mutex::new(None);

pub fn parse(text: &str) -> Vec<Account> {
    text.lines()
        .filter_map(|line| {
            let parts: Vec<&str> = line.split(':').collect();
            if parts.len() < 3 || parts[0].is_empty() {
                return None;
            }
            Some(Account {
                name: parts[0].to_string(),
                id: parts[2].trim().parse().ok()?,
            })
        })
        .collect()
}

async fn source(database: &str) -> Vec<Account> {
    let out = sys::run("getent", &[database], sys::Opts::timeout(10)).await.unwrap_or_default();
    if out.ok && !out.stdout.trim().is_empty() {
        return parse(&out.stdout);
    }
    parse(&sys::read_text(format!("/etc/{database}")))
}

pub async fn accounts() -> Accounts {
    if let Some((at, cached)) = CACHE.lock().unwrap().as_ref()
        && at.elapsed() < Duration::from_secs(60)
    {
        return cached.clone();
    }
    let (mut users, mut groups) = tokio::join!(source("passwd"), source("group"));
    users.sort_by(|a, b| a.name.cmp(&b.name));
    groups.sort_by(|a, b| a.name.cmp(&b.name));
    let accounts = Accounts { users, groups };
    *CACHE.lock().unwrap() = Some((Instant::now(), accounts.clone()));
    accounts
}

/// Names by id, for showing owners.
pub struct Names {
    pub user: HashMap<u32, String>,
    pub group: HashMap<u32, String>,
}

impl Names {
    pub fn user(&self, id: u32) -> String {
        self.user.get(&id).cloned().unwrap_or_else(|| id.to_string())
    }
    pub fn group(&self, id: u32) -> String {
        self.group.get(&id).cloned().unwrap_or_else(|| id.to_string())
    }
}

pub async fn names() -> Names {
    let a = accounts().await;
    // The first account with an id wins, as /etc/passwd is read top to bottom.
    let mut user = HashMap::new();
    for u in a.users.iter().rev() {
        user.insert(u.id, u.name.clone());
    }
    let mut group = HashMap::new();
    for g in a.groups.iter().rev() {
        group.insert(g.id, g.name.clone());
    }
    Names { user, group }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_passwd_lines() {
        let list = parse("root:x:0:0:root:/root:/bin/bash\n\nwww-data:x:33:33::/var/www:/usr/sbin/nologin\nbad\n:x:1:1\n");
        assert_eq!(
            list,
            vec![
                Account {
                    name: "root".into(),
                    id: 0
                },
                Account {
                    name: "www-data".into(),
                    id: 33
                }
            ]
        );
    }
}
