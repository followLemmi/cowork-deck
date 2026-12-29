//! Telling a person who has only a phone by them, by Web Push (ADR-0034, #722).
//!
//! A page on a phone is asleep as soon as it is not looked at, so it cannot tell of
//! anything itself. It leaves here where its messages go, and the machine sends them:
//! to the phone's maker, who passes them on and cannot read them (RFC 8291). What they
//! learn is when, how long and from which address.
//!
//! The key a message is signed with is the phone's, not the machine's. A page may ask
//! for messages from one sender only, and a phone may be paired with several machines.
//! Whoever has the key and the address can put a message on that phone and nothing more.
//!
//! It is sent while nobody is at any client, which the clients say of themselves
//! (`i_am_here`): a window on a desk stays attached when its person has left.

use super::notices::{About, Level};
use crate::events::StatePayload;
use crate::model::SessionState;
use base64::{prelude::BASE64_URL_SAFE_NO_PAD as BASE64, Engine};
use ring::{aead, agreement, hkdf, rand::{SecureRandom, SystemRandom}, signature};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Where a phone's messages go, and what they are sealed and signed with. All but the
/// address in base64, as the browser gives it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Phone {
    pub endpoint: String,
    /// The phone's half of the seal.
    pub p256dh: String,
    pub auth: String,
    /// The sender's key pair.
    pub public: String,
    pub private: String,
}

/// What a notification says, and what a tap on it opens.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Said {
    pub title: String,
    pub body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

/// How long the phone's maker keeps one for a phone that is off.
const KEPT: Duration = Duration::from_secs(24 * 60 * 60);
/// The longest text that is sealed: what fits in the 4096 bytes a message may have.
const LONGEST: usize = 3000;

impl Phone {
    /// Whether messages could be sent to it.
    fn check(&self) -> Result<(), String> {
        if !self.endpoint.starts_with("https://") {
            return Err("the address for notifications begins with https://".into());
        }
        seal(self, b"").and_then(|_| self.sign(0)).map(drop)
    }

    /// Who sends it, for the phone's maker (RFC 8292).
    fn sign(&self, now: u64) -> Result<String, String> {
        let origin = self.endpoint.splitn(4, '/').take(3).collect::<Vec<_>>().join("/");
        let part = |v: serde_json::Value| BASE64.encode(v.to_string());
        let claims = format!("{}.{}", part(json!({ "typ": "JWT", "alg": "ES256" })),
            // Apple refuses one that names nobody.
            part(json!({ "aud": origin, "exp": now + 12 * 60 * 60, "sub": "https://coworkdeck.dev" })));
        let rng = SystemRandom::new();
        let key = signature::EcdsaKeyPair::from_private_key_and_public_key(
            &signature::ECDSA_P256_SHA256_FIXED_SIGNING, &bytes(&self.private)?, &bytes(&self.public)?, &rng,
        ).map_err(|_| "that is no key to sign notifications with")?;
        let signature = key.sign(&rng, claims.as_bytes()).map_err(|_| "a notification could not be signed")?;
        Ok(format!("vapid t={claims}.{}, k={}", BASE64.encode(signature), self.public))
    }
}

fn bytes(text: &str) -> Result<Vec<u8>, String> {
    BASE64.decode(text.trim_end_matches('=')).map_err(|_| "a key for notifications cannot be read".into())
}

struct Long(usize);
impl hkdf::KeyType for Long {
    fn len(&self) -> usize { self.0 }
}

fn expand(salt: &[u8], secret: &[u8], info: &[&[u8]], long: usize) -> Result<Vec<u8>, ring::error::Unspecified> {
    let mut out = vec![0; long];
    hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(secret).expand(info, Long(long))?.fill(&mut out)?;
    Ok(out)
}

/// `text`, for this phone alone (RFC 8291 and 8188).
fn seal(phone: &Phone, text: &[u8]) -> Result<Vec<u8>, String> {
    let (theirs, auth) = (bytes(&phone.p256dh)?, bytes(&phone.auth)?);
    let sealed = || -> Result<Vec<u8>, ring::error::Unspecified> {
        let rng = SystemRandom::new();
        let mine = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng)?;
        let public = mine.compute_public_key()?;
        let secret = agreement::agree_ephemeral(mine, &agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, &theirs), |shared| {
            expand(&auth, shared, &[b"WebPush: info\0", &theirs, public.as_ref()], 32)
        })??;
        let mut salt = [0; 16];
        rng.fill(&mut salt)?;
        let key = expand(&salt, &secret, &[b"Content-Encoding: aes128gcm\0"], 16)?;
        let nonce: [u8; 12] = expand(&salt, &secret, &[b"Content-Encoding: nonce\0"], 12)?.try_into().map_err(|_| ring::error::Unspecified)?;
        // One record, which the 2 says is the last.
        let mut body = [text, &[2]].concat();
        aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &key)?)
            .seal_in_place_append_tag(aead::Nonce::assume_unique_for_key(nonce), aead::Aad::empty(), &mut body)?;
        Ok([&salt[..], &4096u32.to_be_bytes(), &[public.as_ref().len() as u8], public.as_ref(), &body].concat())
    };
    sealed().map_err(|_| "that is no key to seal notifications with".into())
}

/// The phones that asked to be told, by the device each one is.
pub struct Phones {
    path: PathBuf,
    all: Mutex<BTreeMap<String, Phone>>,
}

impl Phones {
    pub fn open(dir: &Path) -> Phones {
        let path = dir.join("push.json");
        let all = std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        Phones { path, all: Mutex::new(all) }
    }

    fn all(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Phone>> {
        self.all.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn change(&self, change: impl FnOnce(&mut BTreeMap<String, Phone>)) -> Result<(), String> {
        let mut all = self.all();
        let mut next = all.clone();
        change(&mut next);
        // Said each time a phone connects.
        if next == *all {
            return Ok(());
        }
        let body = serde_json::to_string_pretty(&next).map_err(|e| e.to_string())?;
        crate::store::Store::write_atomic(&self.path, &body).map_err(|e| e.to_string())?;
        std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
        *all = next;
        Ok(())
    }

    pub fn save(&self, device: &str, phone: Phone) -> Result<(), String> {
        phone.check()?;
        self.change(|all| drop(all.insert(device.into(), phone)))
    }

    pub fn remove(&self, device: &str) -> Result<(), String> {
        self.change(|all| drop(all.remove(device)))
    }

    pub fn none(&self) -> bool {
        self.all().is_empty()
    }

    /// Send it to each of them. Waits for the answers.
    pub fn send(&self, said: &Said) {
        let all: Vec<_> = self.all().iter().map(|(id, p)| (id.clone(), p.clone())).collect();
        for (device, phone) in all {
            match post(&phone, said) {
                Ok(true) => {}
                // The person took the page off, or its notifications.
                Ok(false) => drop(self.remove(&device)),
                Err(why) => eprintln!("warning: a phone was not told ({why})"),
            }
        }
    }
}

/// Whether the phone's maker still knows the phone.
fn post(phone: &Phone, said: &Said) -> Result<bool, String> {
    let mut said = said.clone();
    let cut = |s: &str, n: usize| s.chars().take(n).collect::<String>();
    (said.title, said.body) = (cut(&said.title, 200), cut(&said.body, 400));
    let text = serde_json::to_string(&said).map_err(|e| e.to_string())?;
    if text.len() > LONGEST {
        return Err("it is too long".into());
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).http_status_as_error(false).max_redirects(0).build().new_agent();
    let mut request = agent.post(&phone.endpoint)
        .header("Authorization", phone.sign(now)?)
        .header("Content-Encoding", "aes128gcm")
        .header("Content-Type", "application/octet-stream")
        .header("TTL", KEPT.as_secs().to_string())
        .header("Urgency", "high");
    if let Some(session) = &said.session {
        // Of one session only the last word waits for a phone that is off.
        request = request.header("Topic", &BASE64.encode(blake3::hash(session.as_bytes()).as_bytes())[..32]);
    }
    let mut answer = request.send(&seal(phone, text.as_bytes())?[..]).map_err(|e| e.to_string())?;
    match answer.status().as_u16() {
        200..=299 => Ok(true),
        404 | 410 => Ok(false),
        code => Err(format!("{code} {}", answer.body_mut().read_to_string().unwrap_or_default().chars().take(200).collect::<String>())),
    }
}

/// How long something waits for the person to have left, before it is taken for seen.
/// Longer than a client takes to say that nobody is at it any more.
pub const PATIENCE: Duration = Duration::from_secs(4 * 60);

/// What is asked before a phone is told.
pub struct Ask<'a> {
    pub level: &'a dyn Fn() -> Level,
    /// Whether the person is at a client.
    pub here: &'a dyn Fn() -> bool,
    /// Whether no phone wants to know.
    pub none: &'a dyn Fn() -> bool,
    pub find: &'a dyn Fn(&str, SessionState) -> Option<About>,
}

/// Tell of what comes in through `heard`, until nothing more can.
pub fn tell(heard: Receiver<(Instant, StatePayload)>, pause: Duration, patience: Duration, ask: Ask, say: impl Fn(&str, &str, About)) {
    let mut held: Vec<(Instant, StatePayload, &'static str)> = Vec::new();
    loop {
        let came = if held.is_empty() {
            match heard.recv() { Ok(e) => Some(e), Err(_) => return }
        } else {
            match heard.recv_timeout(pause.min(Duration::from_secs(1))) {
                Ok(e) => Some(e),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        };
        if let Some((at, e)) = came {
            held.retain(|(_, h, _)| h.session != e.session);
            if let Some(what) = (ask.level)().tells(e.state).filter(|_| !(ask.none)()) {
                held.push((at, e, what));
            }
        }
        held.retain(|(at, e, what)| {
            let waited = at.elapsed();
            if waited < pause {
                return true;
            }
            if (ask.here)() {
                return waited < patience;
            }
            if let Some(about) = (ask.find)(&e.session, e.state) {
                say(&e.session, what, about);
            }
            false
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;

    /// A phone, and what it opens its messages with.
    fn phone(endpoint: &str) -> (Phone, agreement::EphemeralPrivateKey) {
        let rng = SystemRandom::new();
        let mine = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng).unwrap();
        let der = signature::EcdsaKeyPair::generate_pkcs8(&signature::ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
        // The private half is 32 bytes at a fixed place in it, the public its end.
        let (private, public) = (&der.as_ref()[36..68], &der.as_ref()[der.as_ref().len() - 65..]);
        let phone = Phone {
            endpoint: endpoint.into(), p256dh: BASE64.encode(mine.compute_public_key().unwrap()), auth: BASE64.encode([7; 16]),
            public: BASE64.encode(public), private: BASE64.encode(private),
        };
        (phone, mine)
    }

    /// As a browser does it.
    fn open(phone: &Phone, mine: agreement::EphemeralPrivateKey, sealed: &[u8]) -> Vec<u8> {
        let (salt, sender, mut body) = (&sealed[..16], &sealed[21..86], sealed[86..].to_vec());
        assert_eq!((&sealed[16..20], sealed[20]), (&4096u32.to_be_bytes()[..], 65));
        let theirs = bytes(&phone.p256dh).unwrap();
        let secret = agreement::agree_ephemeral(mine, &agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, sender), |shared| {
            expand(&bytes(&phone.auth).unwrap(), shared, &[b"WebPush: info\0", &theirs, sender], 32).unwrap()
        }).unwrap();
        let key = expand(salt, &secret, &[b"Content-Encoding: aes128gcm\0"], 16).unwrap();
        let nonce = expand(salt, &secret, &[b"Content-Encoding: nonce\0"], 12).unwrap().try_into().unwrap();
        let text = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &key).unwrap())
            .open_in_place(aead::Nonce::assume_unique_for_key(nonce), aead::Aad::empty(), &mut body).unwrap();
        assert_eq!(text.last(), Some(&2));
        text[..text.len() - 1].to_vec()
    }

    #[test]
    fn a_message_is_opened_by_its_phone_alone_and_says_who_sent_it() {
        let (p, mine) = phone("https://push.example.com/a/b");
        assert_eq!(open(&p, mine, &seal(&p, "Готово".as_bytes()).unwrap()), "Готово".as_bytes());

        let said = p.sign(1000).unwrap();
        let (claims, signature) = said.strip_prefix("vapid t=").unwrap().split_once(", k=").unwrap().0.rsplit_once('.').unwrap();
        signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, bytes(&p.public).unwrap())
            .verify(claims.as_bytes(), &bytes(signature).unwrap()).unwrap();
        let claims: serde_json::Value = serde_json::from_slice(&bytes(claims.split_once('.').unwrap().1).unwrap()).unwrap();
        assert_eq!(claims["aud"], "https://push.example.com");
        assert_eq!(claims["exp"], 1000 + 12 * 60 * 60);
    }

    #[test]
    fn a_phone_is_kept_for_this_user_alone_and_only_if_it_could_be_told() {
        let dir = tempfile::tempdir().unwrap();
        let phones = Phones::open(dir.path());
        let (p, _) = phone("https://push.example.com/a");
        assert!(phones.save("a", Phone { endpoint: "http://push.example.com/a".into(), ..p.clone() }).is_err());
        assert!(phones.save("a", Phone { p256dh: "AAAA".into(), ..p.clone() }).is_err());
        assert!(phones.save("a", Phone { private: p.auth.clone(), ..p.clone() }).is_err());
        assert!(phones.none());
        phones.save("a", p.clone()).unwrap();
        let mode = std::fs::metadata(dir.path().join("push.json")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(Phones::open(dir.path()).all().get("a"), Some(&p));
        phones.remove("a").unwrap();
        assert!(Phones::open(dir.path()).none());
    }

    #[test]
    fn one_that_is_gone_is_forgotten() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let phones = Phones::open(dir.path());
        let (p, mine) = phone(&format!("http://{}/x", server.local_addr().unwrap()));
        phones.all().insert("a".into(), p.clone());
        let answers = std::thread::spawn(move || {
            ["201 Created", "410 Gone"].map(|says| {
                let (mut s, _) = server.accept().unwrap();
                let (mut got, mut some) = (Vec::new(), [0; 4096]);
                let end = loop {
                    let n = s.read(&mut some).unwrap();
                    got.extend(&some[..n]);
                    let Some(at) = got.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                    let head = String::from_utf8_lossy(&got[..at]).to_lowercase();
                    let long: usize = head.split("content-length: ").nth(1).unwrap().lines().next().unwrap().parse().unwrap();
                    if got.len() >= at + 4 + long { break at }
                };
                write!(s, "HTTP/1.1 {says}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").unwrap();
                (String::from_utf8_lossy(&got[..end]).to_lowercase(), got[end + 4..].to_vec())
            })
        });
        let said = Said { title: "Fix the cart".into(), body: "Needs your answer".into(), machine: None, session: Some("s".into()) };
        phones.send(&said);
        assert!(!phones.none());
        phones.send(&said);
        assert!(phones.none());
        let [(head, body), _] = answers.join().unwrap();
        for has in ["authorization: vapid t=", "content-encoding: aes128gcm", "ttl: 86400", "urgency: high", "topic: "] {
            assert!(head.contains(has), "{has} in {head}");
        }
        assert_eq!(open(&p, mine, &body), br#"{"title":"Fix the cart","body":"Needs your answer","session":"s"}"#);
    }

    fn told(here: &'static AtomicBool, leaves: bool, states: &[SessionState], now: SessionState) -> Vec<String> {
        let (tx, rx) = mpsc::channel();
        let said = Mutex::new(Vec::new());
        std::thread::scope(|s| {
            let said = &said;
            s.spawn(move || {
                let ask = Ask {
                    level: &|| Level::All, here: &|| here.load(Ordering::SeqCst), none: &|| false,
                    find: &|_, state| (state == now).then(|| About { title: "Fix the cart".into(), place: None, what: None }),
                };
                tell(rx, Duration::from_millis(5), Duration::from_millis(400), ask, |session, what, About { title, .. }| said.lock().unwrap().push(format!("{session} {title}: {what}")));
            });
            for &state in states {
                tx.send((Instant::now(), StatePayload { session: "s".into(), state })).unwrap();
            }
            std::thread::sleep(Duration::from_millis(100));
            if leaves {
                here.store(false, Ordering::SeqCst);
            }
            std::thread::sleep(Duration::from_millis(500));
            drop(tx);
        });
        said.into_inner().unwrap()
    }

    #[test]
    fn a_phone_is_told_while_nobody_is_at_a_window_or_has_just_left_one() {
        use SessionState::*;
        static AWAY: AtomicBool = AtomicBool::new(false);
        static HERE: AtomicBool = AtomicBool::new(true);
        static LEAVES: AtomicBool = AtomicBool::new(true);
        assert_eq!(told(&AWAY, false, &[Working, WaitingInput], WaitingInput), ["s Fix the cart: Needs your answer"]);
        assert_eq!(told(&AWAY, false, &[WaitingInput, Working], Working), [""; 0], "it was answered at once");
        assert_eq!(told(&HERE, false, &[WaitingInput], WaitingInput), [""; 0], "they are looking");
        assert_eq!(told(&LEAVES, true, &[Done], Done), ["s Fix the cart: Finished"]);
    }
}
