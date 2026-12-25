//! Reference model for line lifetimes. Identities are birth order, never
//! places. A grant is one logical object with holders, not a set of slots.
//! Expiry is computed from the surviving identities after the whole exit.
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Life(pub usize);
pub type Key = (Life, u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lifetime {
    Maker,
    For(Life),
    Pending(Life, Life),
}

#[derive(Debug)]
pub struct Grant {
    pub lifetime: Lifetime,
    pub holders: BTreeSet<Life>,
}

#[derive(Clone, Copy)]
pub struct Reply {
    pub service: Life,
    pub lifetime: Option<Lifetime>,
}

#[derive(Default)]
pub struct Model {
    next: usize,
    pub parents: BTreeMap<Life, Option<Life>>,
    pub grants: BTreeMap<Key, Grant>,
    pub notices: BTreeSet<Key>,
    pub replies: BTreeMap<Life, Reply>,
}

impl Model {
    pub fn birth(&mut self, parent: Option<Life>) -> Life {
        if let Some(p) = parent {
            assert!(self.parents.contains_key(&p));
        }
        self.next += 1;
        let who = Life(self.next);
        self.parents.insert(who, parent);
        who
    }

    pub fn issue(&mut self, key: Key, lifetime: Lifetime, holder: Life) {
        assert!(self.parents.contains_key(&key.0));
        assert!(self.parents.contains_key(&holder));
        assert!(!self.notices.contains(&key));
        let grant = Grant { lifetime, holders: BTreeSet::from([holder]) };
        assert!(self.grants.insert(key, grant).is_none());
    }

    pub fn hand(&mut self, key: Key, from: Life, to: Life) -> bool {
        let Some(g) = self.grants.get_mut(&key) else { return false };
        if self.parents.get(&to) != Some(&Some(from)) || !g.holders.contains(&from) {
            return false;
        }
        if let Lifetime::Pending(owner, target) = g.lifetime {
            if owner != from || target != to {
                return false;
            }
            g.lifetime = Lifetime::For(to);
            g.holders.remove(&from);
        }
        g.holders.insert(to);
        true
    }

    pub fn accept(&mut self, who: Life, key: Key) {
        let grant = &self.grants[&key];
        assert!(grant.holders.contains(&who));
        let reply = Reply { service: key.0, lifetime: Some(grant.lifetime) };
        assert!(self.replies.insert(who, reply).is_none());
    }

    pub fn finish(&mut self, who: Life, service: Life, grant: Option<u64>) -> bool {
        let Some(reply) = self.replies.get(&who).copied() else { return false };
        if reply.service != service {
            return false;
        }
        if let Some(number) = grant {
            let Some(lifetime) = reply.lifetime else { return false };
            self.issue((service, number), lifetime, who);
        }
        self.replies.remove(&who);
        true
    }

    pub fn end(&mut self, root: Life) {
        // Determine descendants from each individual's ancestry before removal.
        let mut live = self.parents.clone();
        live.retain(|&p, _| {
            let mut at = Some(p);
            while let Some(id) = at {
                if id == root {
                    return false;
                }
                at = self.parents[&id];
            }
            true
        });
        let remains = |id: &Life| live.contains_key(id);
        let valid = |scope| match scope {
            Lifetime::Maker => true,
            Lifetime::For(id) => remains(&id),
            Lifetime::Pending(owner, target) => remains(&owner) && remains(&target),
        };
        self.notices.retain(|(maker, _)| remains(maker));
        self.grants.retain(|&key, g| {
            if !remains(&key.0) {
                return false;
            }
            g.holders.retain(remains);
            if !valid(g.lifetime) || g.holders.is_empty() {
                assert!(self.notices.insert(key));
                return false;
            }
            true
        });
        self.replies.retain(|asker, reply| {
            reply.lifetime = reply.lifetime.filter(|&scope| valid(scope));
            remains(asker) && remains(&reply.service)
        });
        self.parents = live;
    }
}
