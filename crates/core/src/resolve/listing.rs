//! Lists the variables a request uses, with the value that wins and the values it shadows.
//!
//! Pure and read-only: precedence comes from `lookup` / `lookup_all` and the sent value from
//! `lookup_var`, so this can never disagree with `resolve`.

use std::collections::{BTreeSet, HashMap};
use std::fmt;

use super::engine::{lookup, lookup_all};
use super::{Location, Scope, VarLookup, VarSource, lookup_var};
use crate::request::{Auth, Body, KeyValue, PartValue, Request};
use crate::template;

/// Every variable of one request in its scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VarListing {
    pub rows: Vec<VarRow>,
}

/// One variable name: where it is used, the value that wins and the values it overrides.
#[derive(Clone, PartialEq, Eq)]
pub struct VarRow {
    pub name: String,
    /// Empty for a name that is set but unused.
    pub used_at: Vec<Location>,
    /// `None` when no layer sets the name.
    pub winner: Option<VarEntry>,
    /// Lower-precedence values, in precedence order.
    pub shadowed: Vec<VarEntry>,
}

/// One layer's value for a name.
#[derive(Clone, PartialEq, Eq)]
pub struct VarEntry {
    pub source: VarSource,
    /// The value as written in that layer.
    pub raw: String,
    /// The expanded value that is sent; set on the winner only (and `None` if expansion fails).
    pub sent: Option<String>,
    /// True for an environment secret and, on the winner, when its expansion used a secret.
    pub secret: bool,
}

impl fmt::Debug for VarEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VarEntry")
            .field("source", &self.source)
            .field("raw", &format_args!("<redacted>"))
            .field(
                "sent",
                &self.sent.as_ref().map(|_| format_args!("<redacted>")),
            )
            .field("secret", &self.secret)
            .finish()
    }
}

impl fmt::Debug for VarRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VarRow")
            .field("name", &self.name)
            .field("used_at", &self.used_at)
            .field("winner", &self.winner)
            .field("shadowed", &self.shadowed)
            .finish()
    }
}

#[derive(Default)]
struct Uses {
    order: Vec<String>,
    places: HashMap<String, Vec<Location>>,
}

impl Uses {
    fn note(&mut self, name: &str, at: &Location) {
        if name.is_empty() || name.starts_with('$') {
            return;
        }
        let places = self.places.entry(name.to_string()).or_insert_with(|| {
            self.order.push(name.to_string());
            Vec::new()
        });
        if !places.contains(at) {
            places.push(at.clone());
        }
    }

    fn scan(&mut self, text: &str, at: &Location) {
        for r in template::var_refs(text) {
            if r.terminated {
                self.note(&r.name, at);
            }
        }
    }
}

/// The request's own auth, or the nearest non-inherited one, as `resolve` picks it.
fn effective_auth<'a>(req: &'a Request, scope: &'a Scope) -> Option<&'a Auth> {
    std::iter::once(&req.auth)
        .chain(scope.folders.iter().rev().map(|f| &f.auth))
        .chain(std::iter::once(&scope.collection.auth))
        .find(|a| !matches!(a, Auth::Inherit))
}

fn auth_fields(auth: &Auth) -> Vec<&str> {
    match auth {
        Auth::None | Auth::Inherit => Vec::new(),
        Auth::Basic { username, password } | Auth::Digest { username, password } => {
            vec![username, password]
        }
        Auth::Bearer { token } => vec![token],
        Auth::ApiKey { name, value, .. } => vec![name, value],
        Auth::AwsSigV4 {
            access_key,
            secret_key,
            session_token,
            region,
            service,
        } => vec![access_key, secret_key, session_token, region, service],
        Auth::OAuth2ClientCredentials {
            token_url,
            client_id,
            client_secret,
            scope,
            ..
        } => vec![token_url, client_id, client_secret, scope],
        Auth::OAuth2AuthCode {
            auth_url,
            token_url,
            client_id,
            client_secret,
            scope,
            ..
        } => vec![auth_url, token_url, client_id, client_secret, scope],
    }
}

fn scan_pairs(uses: &mut Uses, pairs: &[KeyValue], at: impl Fn(&KeyValue) -> Location) {
    for p in pairs.iter().filter(|p| p.enabled) {
        let loc = at(p);
        uses.scan(&p.name, &loc);
        uses.scan(&p.value, &loc);
    }
}

fn collect_uses(req: &Request, scope: &Scope) -> Uses {
    let mut u = Uses::default();
    u.scan(&req.url, &Location::Url);
    for p in &req.path {
        u.scan(&p.value, &Location::PathParam(p.name.clone()));
    }
    scan_pairs(&mut u, &req.params, |p| Location::Param(p.name.clone()));
    let levels = std::iter::once(&scope.collection.headers)
        .chain(scope.folders.iter().map(|f| &f.headers))
        .chain(std::iter::once(&req.headers));
    for level in levels {
        scan_pairs(&mut u, level, |h| Location::Header(h.name.clone()));
    }
    if let Some(auth) = effective_auth(req, scope) {
        for s in auth_fields(auth) {
            u.scan(s, &Location::Auth);
        }
    }
    match &req.body {
        Body::None | Body::File(_) => {}
        Body::Json(t) | Body::Text(t) | Body::Xml(t) => u.scan(&t.content, &Location::Body),
        Body::GraphQl(g) => {
            u.scan(&g.query, &Location::Body);
            u.scan(&g.variables, &Location::Body);
        }
        Body::Form(fields) => scan_pairs(&mut u, fields, |_| Location::Body),
        Body::Multipart(parts) => {
            for p in parts.iter().filter(|p| p.enabled) {
                if let PartValue::Text(t) = &p.value {
                    u.scan(t, &Location::Body);
                }
            }
        }
    }
    // Names reached only through another variable's value. The list grows as we walk it, and a
    // name is added once, so a cycle ends.
    let mut i = 0;
    while i < u.order.len() {
        let name = u.order[i].clone();
        if let Some((raw, _)) = lookup(req, scope, &name) {
            u.scan(raw, &Location::Var(name));
        }
        i += 1;
    }
    u
}

fn row(req: &Request, scope: &Scope, name: &str, used_at: Vec<Location>) -> VarRow {
    let mut layers = lookup_all(req, scope, name).into_iter();
    let winner = layers.next().map(|(raw, source)| {
        let (sent, secret) = match lookup_var(req, scope, name) {
            VarLookup::Found { value, secret, .. } => (Some(value), secret),
            _ => (None, source == VarSource::Secret),
        };
        VarEntry {
            source,
            raw: raw.to_string(),
            sent,
            secret,
        }
    });
    let shadowed = layers
        .map(|(raw, source)| VarEntry {
            secret: source == VarSource::Secret,
            source,
            raw: raw.to_string(),
            sent: None,
        })
        .collect();
    VarRow {
        name: name.to_string(),
        used_at,
        winner,
        shadowed,
    }
}

/// Every variable name `request` uses in `scope`, then every name set but unused.
pub fn list_vars(request: &Request, scope: &Scope) -> VarListing {
    let uses = collect_uses(request, scope);
    let mut rows: Vec<VarRow> = uses
        .order
        .iter()
        .map(|n| row(request, scope, n, uses.places[n].clone()))
        .collect();
    let mut unused: BTreeSet<&str> = BTreeSet::new();
    let layers = std::iter::once(&request.vars)
        .chain(scope.folders.iter().map(|f| &f.vars))
        .chain(scope.environment.iter().flat_map(|e| [&e.secrets, &e.vars]))
        .chain(std::iter::once(&scope.collection.vars));
    for v in layers.flatten() {
        if !uses.places.contains_key(&v.name) {
            unused.insert(&v.name);
        }
    }
    rows.extend(
        unused
            .into_iter()
            .map(|n| row(request, scope, n, Vec::new())),
    );
    VarListing { rows }
}
