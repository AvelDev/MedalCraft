//! Accounts of the community on an Appwrite server. The browser signs in and brings back a
//! short-lived secret; the session made from it stays in the secret storage of the system.
//! Everything else goes through the function `api`: tables and files are closed.
use crate::{
    credentials::CredentialStore,
    google_drive::BrowserOpener,
    oauth::{Answer, LoopbackListener, decode, encode, new_state, open_browser},
};
use async_trait::async_trait;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use medalcraft_core::{
    Error,
    community::{
        Account, Application, Community, CommunityError as Failure, CommunityResult as Result,
        Person, Relation, RelationChange,
    },
    config::CommunitySettings,
};
use reqwest::{Method, RequestBuilder, Response, StatusCode, redirect};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;

/// Names of the entries that hold a session, one in a line, so that all can be removed.
const INDEX: &str = "community";
const FUNCTION: &str = "/functions/api/executions";
/// More than any answer of the server needs.
const MAX_ANSWER: usize = 4 * 1024 * 1024;

pub struct AppwriteCommunity {
    server: String,
    project: String,
    key: String,
    http: reqwest::Client,
    store: Arc<dyn CredentialStore>,
    pub open_browser: BrowserOpener,
    pub sign_in_timeout: Duration,
}

/// Another server or project has another entry, so a session never goes elsewhere.
fn key(s: &CommunitySettings) -> String {
    let hash = Sha256::digest(format!("{}\n{}", s.server, s.project));
    let hash: String = hash[..16].iter().map(|b| format!("{b:02x}")).collect();
    format!("{INDEX}-{hash}")
}

/// Removes the sessions of all servers.
pub fn forget(store: &dyn CredentialStore) -> medalcraft_core::Result<()> {
    for key in store.get(INDEX)?.unwrap_or_default().lines() {
        store.remove(key)?;
    }
    store.remove(INDEX)
}

impl AppwriteCommunity {
    pub fn new(
        settings: &CommunitySettings,
        store: Arc<dyn CredentialStore>,
    ) -> medalcraft_core::Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent("MedalCraft")
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(10))
            // The session must not follow to another address.
            .redirect(redirect::Policy::none())
            .build()
            .map_err(|e| Error::Network(e.to_string()))?;
        Ok(Self {
            server: settings.server.clone(),
            project: settings.project.clone(),
            key: key(settings),
            http,
            store,
            open_browser: Arc::new(open_browser),
            sign_in_timeout: Duration::from_secs(300),
        })
    }

    fn session(&self) -> Result<String> {
        self.store.get(&self.key)?.ok_or(Failure::SignedOut)
    }

    fn remember(&self, session: &str) -> Result<()> {
        let mut index = self.store.get(INDEX)?.unwrap_or_default();
        if !index.lines().any(|k| k == self.key) {
            index = format!("{index}{}\n", self.key);
            self.store.set(INDEX, &index)?;
        }
        Ok(self.store.set(&self.key, session)?)
    }

    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        self.http
            .request(method, format!("{}{path}", self.server))
            .header("X-Appwrite-Project", &self.project)
    }

    /// A request with the session. One that the server does not know is forgotten.
    async fn authorized(&self, method: Method, path: &str, body: Option<Value>) -> Result<Vec<u8>> {
        let session = self.session()?;
        let mut request = self
            .request(method, path)
            .header("X-Appwrite-Session", &session);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let result = answer(request).await;
        if matches!(result, Err(Failure::SignedOut)) {
            self.forget_session(&session)?;
        }
        result
    }

    /// Unless another sign-in has replaced it meanwhile.
    fn forget_session(&self, session: &str) -> Result<()> {
        if self.store.get(&self.key)?.as_deref() == Some(session) {
            self.store.remove(&self.key)?;
        }
        Ok(())
    }

    async fn api(&self, method: &str, path: &str, body: Value) -> Result<Value> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Execution {
            response_status_code: u16,
            response_body: String,
        }
        let session = self.session()?;
        let call = json!({
            "path": path, "method": method, "body": body.to_string(), "async": false,
            "headers": { "content-type": "application/json" },
        });
        let bytes = self.authorized(Method::POST, FUNCTION, Some(call)).await?;
        let e: Execution = parse(&bytes)?;
        let body: Value = serde_json::from_str(&e.response_body).unwrap_or_default();
        match (e.response_status_code, body["error"].as_str()) {
            (200, _) => Ok(body),
            (_, Some("signed_out")) => {
                self.forget_session(&session)?;
                Err(Failure::SignedOut)
            }
            (_, Some(code)) => {
                if code == "deleted" {
                    self.forget_session(&session)?;
                }
                Err(Failure::Refused(code.to_owned()))
            }
            (status, None) => Err(Failure::Unexpected(format!("the function gave {status}"))),
        }
    }
}

fn parse<T: for<'a> Deserialize<'a>>(bytes: &[u8]) -> Result<T> {
    serde_json::from_slice(bytes)
        .map_err(|_| Failure::Unexpected("not an answer of Appwrite".into()))
}

fn offline(e: &reqwest::Error) -> Failure {
    // The address may hold secrets.
    let what = if e.is_timeout() {
        "timeout"
    } else if e.is_connect() {
        "no connection"
    } else {
        "connection lost"
    };
    Failure::Offline(what.into())
}

async fn read(mut response: Response) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    while let Some(part) = response.chunk().await.map_err(|e| offline(&e))? {
        bytes.extend_from_slice(&part);
        if bytes.len() > MAX_ANSWER {
            return Err(Failure::Unexpected("the answer is too long".into()));
        }
    }
    Ok(bytes)
}

async fn answer(request: RequestBuilder) -> Result<Vec<u8>> {
    let response = request.send().await.map_err(|e| offline(&e))?;
    let status = response.status();
    let bytes = read(response).await?;
    if status.is_success() {
        return Ok(bytes);
    }
    let problem: Value = serde_json::from_slice(&bytes).unwrap_or_default();
    let kind = problem["type"].as_str().unwrap_or_default();
    Err(match status {
        StatusCode::UNAUTHORIZED if !kind.is_empty() => Failure::SignedOut,
        StatusCode::PAYMENT_REQUIRED => Failure::Limit,
        StatusCode::FORBIDDEN if kind == "general_resource_blocked" => Failure::Limit,
        StatusCode::TOO_MANY_REQUESTS => Failure::Refused("too_often".into()),
        s if s.is_server_error() => Failure::Offline(format!("HTTP {}", s.as_u16())),
        s => Failure::Unexpected(format!("HTTP {} {kind}", s.as_u16())),
    })
}

fn account(body: &Value) -> Result<Account> {
    let text = |name: &str| body[name].as_str().unwrap_or_default().to_owned();
    match body["state"].as_str() {
        Some("new") => Ok(Account::New {
            suggested_nick: text("suggested_nick"),
        }),
        Some("active") => Ok(Account::Active {
            nick: text("nick"),
            has_avatar: body["avatar"].is_string(),
        }),
        _ => Err(Failure::Unexpected("no state of the account".into())),
    }
}

/// `None` when nothing connects the two, or for a kind that this version does not know.
fn person(body: &Value) -> Option<Person> {
    let text = |name: &str| body[name].as_str().map(str::to_owned);
    Some(Person {
        id: text("id")?,
        nick: text("nick")?,
        relation: match body["state"].as_str()? {
            "friend" => Relation::Friend {
                online: body["online"].as_bool()?,
                game: text("game"),
            },
            "received" => Relation::Received,
            "sent" => Relation::Sent,
            "blocked" => Relation::Blocked,
            _ => return None,
        },
    })
}

/// Appwrite gives the session only as a cookie.
fn session_cookie(response: &Response, project: &str) -> Option<String> {
    let name = format!("a_session_{project}=");
    response
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|c| c.to_str().ok()?.strip_prefix(&name))
        .map(|c| decode(c.split(';').next().unwrap_or_default()))
        .find(|c| !c.is_empty())
}

#[async_trait]
impl Community for AppwriteCommunity {
    fn signed_in(&self) -> Result<bool> {
        Ok(self.store.get(&self.key)?.is_some())
    }

    async fn sign_in(&self, cancel: CancellationToken) -> Result<()> {
        let state = new_state()?;
        let listener = LoopbackListener::bind().await.map_err(Failure::Local)?;
        let back = encode(&listener.redirect_uri);
        (self.open_browser)(&format!(
            "{}/account/tokens/oauth2/discord?project={}&success={back}&failure={back}&state={state}",
            self.server,
            encode(&self.project),
        ))?;
        let answer = listener
            .wait(&state, "secret", self.sign_in_timeout, cancel.clone())
            .await
            .map_err(|e| match e {
                Error::Cancelled => Failure::Cancelled,
                e => Failure::Local(e),
            })?;
        let params = match answer {
            Answer::Accepted(params) => params,
            Answer::Denied(e) => {
                let e: Value = serde_json::from_str(&e).unwrap_or_default();
                let kind = e["type"].as_str().unwrap_or("unknown");
                return Err(Failure::SignIn(kind.into()));
            }
            Answer::Forged => return Err(Failure::Forged),
            Answer::TimedOut => return Err(Failure::NoAnswer),
        };
        let token = json!({ "userId": params.get("userId"), "secret": params.get("secret") });
        let request = self.request(Method::POST, "/account/sessions/token");
        let exchange = async {
            let response = request.json(&token).send().await.map_err(|e| offline(&e))?;
            if response.status() != StatusCode::CREATED {
                let status = response.status().as_u16();
                return Err(Failure::SignIn(format!("HTTP {status}")));
            }
            session_cookie(&response, &self.project)
                .ok_or_else(|| Failure::Unexpected("no session in the answer".into()))
        };
        let session = tokio::select! {
            _ = cancel.cancelled() => return Err(Failure::Cancelled),
            session = exchange => session?,
        };
        self.remember(&session)
    }

    async fn sign_out(&self) -> Result<()> {
        let session = self.session()?;
        let request = self
            .request(Method::DELETE, "/account/sessions/current")
            .header("X-Appwrite-Session", &session);
        self.store.remove(&self.key)?;
        match answer(request).await {
            Ok(_) | Err(Failure::SignedOut) => Ok(()),
            Err(e) => Err(e),
        }
    }

    async fn account(&self) -> Result<Account> {
        account(&self.api("GET", "/me", json!({})).await?)
    }

    async fn join(&self, a: &Application) -> Result<Account> {
        let body =
            json!({ "nick": a.nick, "invite": a.invite, "adult": a.adult, "terms": a.terms });
        account(&self.api("POST", "/join", body).await?)
    }

    async fn rename(&self, nick: &str) -> Result<Account> {
        account(&self.api("PATCH", "/me", json!({ "nick": nick })).await?)
    }

    async fn set_avatar(&self, jpeg: Option<&[u8]>) -> Result<Account> {
        let answer = match jpeg {
            Some(jpeg) => {
                let body = json!({ "image": STANDARD.encode(jpeg) });
                self.api("PUT", "/avatar", body).await?
            }
            None => self.api("DELETE", "/avatar", json!({})).await?,
        };
        account(&answer)
    }

    async fn avatar(&self) -> Result<Vec<u8>> {
        let answer = self.api("GET", "/avatar", json!({})).await?;
        STANDARD
            .decode(answer["image"].as_str().unwrap_or_default())
            .map_err(|_| Failure::Unexpected("not a picture".into()))
    }

    async fn export(&self) -> Result<String> {
        let answer = self.api("GET", "/export", json!({})).await?;
        serde_json::to_string_pretty(&answer).map_err(|e| Failure::Unexpected(e.to_string()))
    }

    async fn delete(&self) -> Result<()> {
        let session = self.session()?;
        self.api("DELETE", "/me", json!({})).await?;
        self.forget_session(&session)
    }

    async fn people(&self) -> Result<Vec<Person>> {
        let answer = self.api("GET", "/friends", json!({})).await?;
        let people = answer["people"].as_array();
        let people = people.ok_or_else(|| Failure::Unexpected("no list of people".into()))?;
        Ok(people.iter().filter_map(person).collect())
    }

    async fn invite(&self, nick: &str) -> Result<Person> {
        let answer = self
            .api("POST", "/friends", json!({ "nick": nick }))
            .await?;
        person(&answer["person"]).ok_or_else(|| Failure::Unexpected("no person".into()))
    }

    async fn change_relation(&self, id: &str, change: RelationChange) -> Result<Option<Person>> {
        let action = match change {
            RelationChange::Accept => "accept",
            RelationChange::Decline => "decline",
            RelationChange::Cancel => "cancel",
            RelationChange::Remove => "remove",
            RelationChange::Block => "block",
            RelationChange::Unblock => "unblock",
        };
        let body = json!({ "id": id, "action": action });
        let answer = self.api("PATCH", "/friends", body).await?;
        Ok(person(&answer["person"]))
    }

    async fn share_status(&self, game: Option<&str>) -> Result<()> {
        self.api("PUT", "/status", json!({ "game": game })).await?;
        Ok(())
    }

    async fn clear_status(&self) -> Result<()> {
        self.api("DELETE", "/status", json!({})).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials::MemoryCredentialStore;
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{body_partial_json, header, method, path},
    };

    fn community(server: &str, store: &Arc<MemoryCredentialStore>) -> AppwriteCommunity {
        let settings = CommunitySettings {
            server: server.into(),
            project: "medalcraft".into(),
            status: false,
        };
        AppwriteCommunity::new(&settings, store.clone()).unwrap()
    }

    fn browser(answer: impl Fn(&str) -> String + Send + Sync + 'static) -> BrowserOpener {
        Arc::new(move |url| {
            let query = crate::oauth::parse_query(url.split_once('?').unwrap().1);
            assert_eq!(query["project"], "medalcraft");
            let back = format!("{}/?{}", query["success"], answer(&query["state"]));
            tokio::spawn(reqwest::get(back));
            Ok(())
        })
    }

    async fn function(server: &MockServer, status: u16, body: Value) {
        let answer = json!({ "responseStatusCode": status, "responseBody": body.to_string() });
        Mock::given(method("POST"))
            .and(path(FUNCTION))
            .and(header("X-Appwrite-Session", "se+ja=="))
            .and(header("X-Appwrite-Project", "medalcraft"))
            .respond_with(ResponseTemplate::new(201).set_body_json(answer))
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn the_browser_signs_in_and_the_session_stays_with_its_server() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/account/sessions/token"))
            .and(body_partial_json(json!({ "userId": "u1", "secret": "s1" })))
            .respond_with(
                ResponseTemplate::new(201)
                    .append_header("set-cookie", "a_session_medalcraft_legacy=other; path=/")
                    .append_header("set-cookie", "a_session_medalcraft=se%2Bja%3D%3D; path=/"),
            )
            .mount(&server)
            .await;
        function(
            &server,
            200,
            json!({ "state": "active", "nick": "ala", "avatar": null }),
        )
        .await;
        let store = Arc::new(MemoryCredentialStore::default());
        let mut c = community(&server.uri(), &store);
        assert!(matches!(c.account().await, Err(Failure::SignedOut)));
        c.open_browser = browser(|state| format!("userId=u1&secret=s1&state={state}"));
        c.sign_in(CancellationToken::new()).await.unwrap();
        assert!(c.signed_in().unwrap());
        let expected = Account::Active {
            nick: "ala".into(),
            has_avatar: false,
        };
        assert_eq!(c.account().await.unwrap(), expected);

        let other = community("https://example.com/v1", &store);
        assert!(!other.signed_in().unwrap());
        assert!(matches!(other.account().await, Err(Failure::SignedOut)));
        other.remember("x").unwrap();
        forget(store.as_ref()).unwrap();
        assert!(!c.signed_in().unwrap() && !other.signed_in().unwrap());
        assert_eq!(store.get(INDEX).unwrap(), None);
    }

    #[tokio::test]
    async fn a_foreign_answer_a_refusal_and_silence_give_no_session() {
        let store = Arc::new(MemoryCredentialStore::default());
        let mut c = community("http://127.0.0.1:9", &store);
        c.open_browser = browser(|_| "userId=u1&secret=s1&state=other".into());
        let result = c.sign_in(CancellationToken::new()).await;
        assert!(matches!(result, Err(Failure::Forged)), "{result:?}");

        c.open_browser = browser(|state| {
            let error = encode(r#"{"type":"user_count_exceeded","code":501}"#);
            format!("error={error}&state={state}")
        });
        let result = c.sign_in(CancellationToken::new()).await;
        assert!(matches!(result, Err(Failure::SignIn(k)) if k == "user_count_exceeded"));

        c.open_browser = Arc::new(|_| Ok(()));
        c.sign_in_timeout = Duration::from_millis(50);
        let result = c.sign_in(CancellationToken::new()).await;
        assert!(matches!(result, Err(Failure::NoAnswer)));
        c.sign_in_timeout = Duration::from_secs(60);
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(matches!(c.sign_in(cancel).await, Err(Failure::Cancelled)));
        assert!(!c.signed_in().unwrap());
    }

    #[tokio::test]
    async fn an_ended_session_is_forgotten_and_other_problems_keep_it() {
        for (status, body, kept) in [
            (401, json!({ "type": "general_unauthorized_scope" }), false),
            // For example a page of a hotel network.
            (401, json!("sign in"), true),
            (402, json!({}), true),
            (429, json!({}), true),
            (404, json!({ "type": "project_not_found" }), true),
            (302, json!({}), true),
            (500, json!({}), true),
        ] {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .respond_with(
                    ResponseTemplate::new(status)
                        .append_header("location", "/elsewhere")
                        .set_body_json(&body),
                )
                .mount(&server)
                .await;
            let store = Arc::new(MemoryCredentialStore::default());
            let c = community(&server.uri(), &store);
            c.remember("session").unwrap();
            let e = c.account().await.unwrap_err();
            assert_eq!(c.signed_in().unwrap(), kept, "{status}: {e}");
            assert_eq!(matches!(e, Failure::SignedOut), !kept, "{status}: {e}");
            assert_eq!(matches!(e, Failure::Limit), status == 402, "{status}: {e}");
            assert_eq!(server.received_requests().await.unwrap().len(), 1);
        }
        let store = Arc::new(MemoryCredentialStore::default());
        let c = community("http://127.0.0.1:9", &store);
        c.remember("session").unwrap();
        assert!(matches!(c.account().await, Err(Failure::Offline(_))));
        assert!(c.signed_in().unwrap());
        // Gone from this computer although the server does not know.
        assert!(matches!(c.sign_out().await, Err(Failure::Offline(_))));
        assert!(!c.signed_in().unwrap());
    }

    #[tokio::test]
    async fn people_and_the_status() {
        let server = MockServer::start().await;
        let list = json!({ "people": [
            { "id": "a", "state": "friend", "nick": "ala", "online": true, "game": "Game" },
            { "id": "b", "state": "sent", "nick": "ola" },
            { "id": "c", "state": "z przyszłości", "nick": "ewa" },
        ], "person": { "id": "a", "state": "none" } });
        function(&server, 200, list).await;
        let store = Arc::new(MemoryCredentialStore::default());
        let c = community(&server.uri(), &store);
        assert!(matches!(
            c.share_status(Some("Game")).await,
            Err(Failure::SignedOut)
        ));
        assert!(server.received_requests().await.unwrap().is_empty());
        c.remember("se+ja==").unwrap();
        let person = |id: &str, nick: &str, relation| Person {
            id: id.into(),
            nick: nick.into(),
            relation,
        };
        let friend = Relation::Friend {
            online: true,
            game: Some("Game".into()),
        };
        let expected = [
            person("a", "ala", friend),
            person("b", "ola", Relation::Sent),
        ];
        assert_eq!(c.people().await.unwrap(), expected);
        let gone = c.change_relation("a", RelationChange::Remove).await;
        assert_eq!(gone.unwrap(), None);
        c.share_status(Some("Game")).await.unwrap();
        c.clear_status().await.unwrap();
        let sent: Vec<Value> = server.received_requests().await.unwrap()[1..]
            .iter()
            .map(|r| r.body_json().unwrap())
            .collect();
        let call = |i: usize| {
            let body: Value = serde_json::from_str(sent[i]["body"].as_str().unwrap()).unwrap();
            (sent[i]["method"].clone(), sent[i]["path"].clone(), body)
        };
        let remove = json!({ "id": "a", "action": "remove" });
        assert_eq!(call(0), (json!("PATCH"), json!("/friends"), remove));
        let game = json!({ "game": "Game" });
        assert_eq!(call(1), (json!("PUT"), json!("/status"), game));
        assert_eq!(call(2), (json!("DELETE"), json!("/status"), json!({})));
    }

    #[tokio::test]
    async fn refusals_of_the_function_have_a_code() {
        for (status, code, kept) in [
            (409, "nick_taken", true),
            (410, "deleted", false),
            (401, "signed_out", false),
        ] {
            let server = MockServer::start().await;
            function(&server, status, json!({ "error": code })).await;
            let store = Arc::new(MemoryCredentialStore::default());
            let c = community(&server.uri(), &store);
            c.remember("se+ja==").unwrap();
            let e = c.rename("ala").await.unwrap_err();
            assert!(
                e.to_string().contains(&code.replace('_', " ")) || e.to_string().contains(code)
            );
            assert_eq!(c.signed_in().unwrap(), kept, "{code}");
        }
    }
}
