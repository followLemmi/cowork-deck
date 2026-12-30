//! A sync server in memory, for the tests. It does what `cloud/src` does.

use super::wire::{DoorLeft, Page, Record, Refusal, Server, AT_ONCE};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

#[derive(Default)]
struct Kept {
    epoch: u32,
    /// Each machine's token.
    devices: BTreeMap<String, String>,
    boxes: BTreeMap<String, String>,
    /// By the word of admission, and whether it is for one machine only.
    admissions: BTreeMap<String, bool>,
    /// In the order they were last written.
    records: Vec<Record>,
    /// How many writes there were before each of `records`.
    at: Vec<u64>,
    writes: u64,
}

#[derive(Default)]
pub struct Fake {
    vaults: Mutex<HashMap<String, Kept>>,
    doors: Mutex<HashMap<String, (String, String)>>,
    pub down: AtomicBool,
    pub asked: AtomicUsize,
    /// Everything it was ever sent, for what a test says must not be in there.
    pub heard: Mutex<String>,
}

impl Fake {
    /// Let the time of every code run out.
    pub fn codes_run_out(&self) {
        let mut vaults = self.vaults.lock().unwrap();
        for v in vaults.values_mut() {
            v.admissions.retain(|_, once| !*once);
        }
    }

    /// Change a record behind everybody's back.
    pub fn tamper(&self, vault: &str, how: impl FnOnce(&mut Vec<Record>)) {
        how(&mut self.vaults.lock().unwrap().get_mut(vault).unwrap().records);
    }

    fn put_door(&self, v: &mut Kept, vault: &str, door: &Value) {
        let door: DoorLeft = serde_json::from_value(door.clone()).unwrap();
        if door.seconds.is_none() {
            v.admissions.retain(|_, once| *once);
        }
        v.admissions.insert(door.admission, door.seconds.is_some());
        self.doors.lock().unwrap().insert(door.name, (vault.into(), door.sealed));
    }
}

impl Server for Fake {
    fn call(&self, path: &str, token: Option<&str>, body: Value) -> Result<Value, Refusal> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        if self.down.load(Ordering::SeqCst) {
            return Err(Refusal::Unreachable("there is no network.".into()));
        }
        self.heard.lock().unwrap().push_str(&format!("{path} {body}\n"));
        let [kind, id, op] = path.split('/').collect::<Vec<_>>()[..] else { panic!("{path}") };
        let mut vaults = self.vaults.lock().unwrap();
        if kind == "door" {
            let (_, sealed) = self.doors.lock().unwrap().get(id).cloned().ok_or(Refusal::NoDoor)?;
            return Ok(json!({ "sealed": sealed }));
        }
        let token = token.expect("a vault is asked with a token");
        let text = |name: &str| body[name].as_str().unwrap().to_string();
        if op == "create" {
            if vaults.contains_key(id) {
                return Err(Refusal::Said("There is such a vault already.".into()));
            }
            let mut v = Kept { epoch: 1, ..Kept::default() };
            v.devices.insert(text("device"), token.into());
            self.put_door(&mut v, id, &body["door"]);
            vaults.insert(id.into(), v);
            return Ok(json!({}));
        }
        let v = vaults.get_mut(id).ok_or(Refusal::Out)?;
        if op == "join" {
            let once = *v.admissions.get(&text("admission")).ok_or(Refusal::NoDoor)?;
            if once {
                v.admissions.remove(&text("admission"));
            }
            v.devices.insert(text("device"), token.into());
            return Ok(json!({}));
        }
        let me = v.devices.iter().find(|(_, t)| *t == token).map(|(d, _)| d.clone()).ok_or(Refusal::Out)?;
        match op {
            "door" => self.put_door(v, id, &body["door"]),
            "changes" => {
                let since = body["since"].as_u64().unwrap();
                let first = v.at.partition_point(|at| *at <= since);
                let records = v.records[first..].iter().take(AT_ONCE).cloned().collect::<Vec<_>>();
                let last = first + records.len();
                let cursor = if last == 0 { since } else { v.at[last - 1].max(since) };
                let page = Page { more: last < v.records.len(), cursor, epoch: v.epoch, records };
                return Ok(json!({ "records": page.records, "cursor": page.cursor, "more": page.more, "epoch": page.epoch }));
            }
            "write" => {
                let records = body["records"].as_array().unwrap();
                if records.iter().any(|r| r["epoch"].as_u64() != Some(v.epoch as u64)) {
                    return Err(Refusal::Epoch);
                }
                let mut written = Vec::new();
                for r in records {
                    let id = r["id"].as_str().unwrap();
                    let there = v.records.iter().position(|x| x.id == id);
                    let version = there.map_or(0, |i| v.records[i].version);
                    let good = r["expected"].as_u64() == Some(version);
                    if good {
                        if let Some(i) = there {
                            v.records.remove(i);
                            v.at.remove(i);
                        }
                        v.writes += 1;
                        v.at.push(v.writes);
                        v.records.push(Record { id: id.into(), version: version + 1, epoch: v.epoch, sealed: r["sealed"].as_str().unwrap().into() });
                    }
                    written.push(good);
                }
                return Ok(json!({ "written": written }));
            }
            "rotate" => {
                if body["epoch"].as_u64() != Some(v.epoch as u64 + 1) {
                    return Err(Refusal::Epoch);
                }
                v.epoch += 1;
                v.boxes = serde_json::from_value(body["boxes"].clone()).unwrap();
                let stays = v.boxes.clone();
                v.devices.retain(|d, _| stays.contains_key(d));
                v.admissions.clear();
                self.put_door(v, id, &body["door"]);
            }
            "keys" => return v.boxes.get(&me).map(|sealed| json!({ "sealed": sealed })).ok_or(Refusal::Out),
            "leave" => {
                v.devices.remove(&me);
                v.boxes.remove(&me);
            }
            "erase" => {
                vaults.remove(id);
                self.doors.lock().unwrap().retain(|_, (vault, _)| vault != id);
            }
            _ => panic!("{path}"),
        }
        Ok(json!({}))
    }
}
