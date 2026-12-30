//! Starts the phone endpoint alone, with no database and no Construct host, opens a pairing and
//! prints what a phone needs. It runs until it is stopped, so a phone test can pair against it.
//!
//! ```text
//! cargo run -p construct-agent --example phone_pairing -- [--dir DIR] [--bind ADDR] [--host IP] [--minutes N] [--data FILE]
//! ```
//!
//! `--dir` keeps the certificate and the paired phones (a new temporary directory by default),
//! `--bind` is the address to listen on (`0.0.0.0:0`, any free port, by default), `--host` is the
//! address to put in the QR payload (this computer's address on its network by default) and
//! `--minutes` is how long the pairing stays open (5 by default). With `--control`, send
//! `unpair` on stdin to remove the paired phones, `erase` to act as if everything about the
//! person was just erased (the paired phones see a new reset marker at their next check), or
//! `stop` to stop the endpoint.
//!
//! With `--data FILE` the endpoint also answers the sync commands (facts, chats and dashboard
//! numbers) from a JSON file of made-up data. The file is read again at every command, so a test
//! may change it while the program runs:
//!
//! ```json
//! {
//!   "zone": "Europe/Berlin",
//!   "facts": {"version": 1, "items": [{"fact_id": "f1", "entity_kind": "skill",
//!             "property": "skills", "value": {"name": "Rust"}, "stored_at": "2026-11-01T10:00:00Z"}]},
//!   "chats": [{"id": "c1", "title": "Hello", "started": "2026-11-01T10:00:00Z",
//!              "items": [{"kind": "message", "role": "user", "time": "2026-11-01T10:00:00Z", "text": "Hi"}]}],
//!   "document": null,
//!   "sessions": [{"tool": "claude", "session": "s1", "project": "/w/app", "ticket": "",
//!                 "minutes": ["2026-11-01T10:00:00Z", "2026-11-01T10:01:00Z"]}]
//! }
//! ```
//!
//! A `null` or missing `document` is the default dashboard; `minutes` are UTC times of minutes
//! with activity. A chat may also say where it was started (`"origin"`: `computer`, `phone` or
//! `continued`; `computer` by default) and when it was deleted (`"deleted_at"`, a UTC RFC 3339
//! time; it then shows no title and no items). How to stop and start it again is in the README.
//!
//! The endpoint also takes what a phone sends: the turns of a chat (`sync-push-chat`) and the
//! delete of a chat (`sync-delete-chat`). It writes them into the same file, with the rules of the
//! agent: turns after the last item the phone had seen are added to the chat, or to a new chat (a
//! fork, origin `continued`, with a made id) when the file holds items after it; a place the file
//! does not hold is refused as `unknown seen`; a chat that was deleted takes nothing and says so;
//! a push or a delete that is sent again changes nothing.
//!
//! A file with `"suggestions"` (a list of `suggestion` items, see `construct_agent::phone::suggestions`)
//! also answers `sync-suggestions` and takes a close, a dismiss and a run of one, with the rules of the
//! agent. No agent runs: a run stays `running` until the test writes its end into the file. A suggestion
//! with `"no_folder": true` refuses its run as a computer that knows no folder to work in does. What a run
//! has done is its `"steps"`, a list of `{"kind", "text"}` the test writes too; a reply adds its own.
//!
//! A file with `"notes"` (an object of texts by their id) also has the type [`NOTE_TYPE`](unix::NOTE_TYPE), which only
//! this program knows: a phone reads the notes and sends its own, so a test sees a type go both ways that the sync
//! was not made for.
//!
//! The output is one `name: value` line each, `payload`, `address`, `code`, `fingerprint` and
//! `dir`, then `ready`, flushed, as the last line before the program waits.

#[cfg(unix)]
mod unix {
    use std::io::{BufRead, Write};
    use std::net::{IpAddr, SocketAddr};
    use std::path::PathBuf;
    use std::time::Duration;

    use std::sync::Arc;

    use chat_core::chat::valid_id;
    use connectors::Role;
    use construct_agent::activity::rules::{SessionMinutes, minute_number};
    use construct_agent::chat::from_phone::{
        COMPUTER, CONTINUED, PHONE, PhoneTurn, Push, Taken, fork_id,
    };
    use construct_agent::dashboard::Source;
    use construct_agent::dashboard_numbers::Data as Activity;
    use construct_agent::phone::act::{Act, Asked};
    use construct_agent::phone::objects::{Collection, Listed, Object, Taken as Took};
    use construct_agent::phone::steps::Steps;
    use construct_agent::phone::sync::{
        ChatRead, Data, Engine, FactsRead, Reason, Zone, local_calendar,
    };
    use construct_agent::phone::{Service, lan_address};
    use construct_agent::suggest::progress::{Entry, Kind, Page};
    use serde_json::{Value, json};

    /// The mark of a suggestion in the file whose run is refused; the phone never sees it.
    const NO_FOLDER: &str = "no_folder";
    /// The ids of the presses the computer did on a suggestion, which its items do not have.
    const PRESSES: &str = "presses";
    /// What the run of a suggestion has done, which `sync-suggestion-steps` gives and its items do not have.
    const STEPS: &str = "steps";
    /// The presses that wait until a suggestion is added as the person's item, and the ones that ended with nothing
    /// kept. The test ends the adding in the file.
    const ADDING: &str = "adding";
    const NOT_KEPT: &str = "not_kept";

    /// The type of the notes: made up, and known to no part of the sync.
    pub const NOTE_TYPE: &str = "gts.cf.construct.core.synced.v1~cf.construct.test.note.v1~";

    /// Made-up data, read from the file again at every call.
    struct FileData(PathBuf);

    /// The notes of the file.
    struct Notes(FileData);

    impl Collection for Notes {
        fn type_id(&self) -> &str {
            NOTE_TYPE
        }

        fn list(&self) -> Option<Result<Listed, Reason>> {
            Some(self.0.read().and_then(|file| {
                let notes = file["notes"].as_object().ok_or("notes unavailable")?;
                Ok(Listed {
                    token: format!("notes {}", file["notes"]),
                    objects: notes
                        .iter()
                        .map(|(id, text)| Object {
                            id: id.clone(),
                            body: json!({ "text": text }),
                        })
                        .collect(),
                })
            }))
        }

        fn take(&self, id: &str, body: &Value, _erased: &dyn Fn() -> bool) -> Result<Took, Reason> {
            let text = body["text"].as_str().ok_or("invalid sync request")?;
            let mut file = self.0.read()?;
            let notes = file["notes"].as_object_mut().ok_or("notes unavailable")?;
            notes.insert(id.to_owned(), json!(text));
            self.0.write(&file)?;
            Ok(Took {
                type_id: NOTE_TYPE.to_owned(),
                id: id.to_owned(),
                object: Some(body.clone()),
            })
        }
    }

    impl FileData {
        fn read(&self) -> Result<Value, Reason> {
            let text =
                std::fs::read_to_string(&self.0).map_err(|_| "the data file is unreadable")?;
            serde_json::from_str(&text).map_err(|_| "the data file is not JSON")
        }

        /// Writes the file whole at once, so that a reader never sees half of it.
        fn write(&self, file: &Value) -> Result<(), Reason> {
            let mut part = self.0.clone().into_os_string();
            part.push(".part");
            let part = PathBuf::from(part);
            std::fs::write(&part, file.to_string()).map_err(|_| "cannot save")?;
            std::fs::rename(&part, &self.0).map_err(|_| "cannot save")
        }
    }

    /// The chat of the file with this id, as it stands in `file["chats"]`.
    fn position(file: &Value, id: &str) -> Option<usize> {
        file["chats"]
            .as_array()?
            .iter()
            .position(|chat| chat["id"] == id)
    }

    fn deleted(chat: &Value) -> bool {
        chat["deleted_at"].is_string()
    }

    /// Where the turns of a push start among the `items` of the chat: after the last item of the time `seen`. A
    /// `seen` that no item has (the computer forgot the chat, or never had it) is refused, like the agent does, so
    /// that the phone sends the chat again.
    fn after_seen(items: &[Value], seen: Option<&str>) -> Result<usize, Reason> {
        let Some(time) = seen else { return Ok(0) };
        let at = items.iter().rposition(|item| item["time"] == time);
        at.map(|at| at + 1).ok_or("unknown seen")
    }

    fn message(turn: &PhoneTurn) -> Value {
        json!({
            "kind": "message",
            "role": if turn.role == Role::User { "user" } else { "assistant" },
            "time": turn.time,
            "text": turn.text,
        })
    }

    /// Whether the phone can run the option with this id on the suggestion.
    fn has_option(suggestion: &Value, option: &str) -> bool {
        suggestion["choices"]
            .as_array()
            .is_some_and(|choices| choices.iter().any(|choice| choice["id"] == option))
    }

    /// Whether nothing the suggestion offers runs the agent, so that it takes an instruction.
    fn takes_words(suggestion: &Value) -> bool {
        suggestion["choices"].as_array().is_none_or(|choices| {
            choices
                .iter()
                .all(|c| c["id"] == "dismiss" || c["id"] == "add_item")
        })
    }

    /// A suggestion as the phone reads it, without what is only for this program.
    fn sent(mut suggestion: Value) -> Value {
        if let Some(item) = suggestion.as_object_mut() {
            item.remove(NO_FOLDER);
            item.remove(PRESSES);
            item.remove(STEPS);
            item.remove(ADDING);
            item.remove(NOT_KEPT);
        }
        suggestion
    }

    fn has_press(presses: &Value, press: &str) -> bool {
        presses
            .as_array()
            .is_some_and(|presses| presses.iter().any(|p| p == press))
    }

    /// Adds `press` to the presses of the suggestion that are kept under `key`.
    fn keep_press(suggestion: &mut Value, key: &str, press: &str) -> Result<(), Reason> {
        if suggestion[key].is_null() {
            suggestion[key] = json!([]);
        }
        let presses = suggestion[key].as_array_mut();
        presses.ok_or("suggestions unavailable")?.push(json!(press));
        Ok(())
    }

    /// The same turn, as the computer holds it: the phone's turns are told apart by their time, role and text.
    fn same(item: &Value, turn: &Value) -> bool {
        ["kind", "role", "time", "text"]
            .iter()
            .all(|key| item[*key] == turn[*key])
    }

    /// The title of a chat that is made of turns of the phone: the start of its first message of the person.
    fn title_of(turns: &[Value]) -> String {
        turns
            .iter()
            .find(|turn| turn["role"] == "user")
            .and_then(|turn| turn["text"].as_str())
            .map(|text| text.chars().take(chat_core::chat::TITLE_CHARS).collect())
            .unwrap_or_default()
    }

    /// Where a chat of the file was started, as the sync tells it.
    fn origin_of(chat: &Value) -> &'static str {
        match chat["origin"].as_str() {
            Some(PHONE) => PHONE,
            Some(CONTINUED) => CONTINUED,
            _ => COMPUTER,
        }
    }

    impl Data for FileData {
        fn facts(&self) -> Result<FactsRead, Reason> {
            let file = self.read()?;
            Ok(FactsRead {
                version: file["facts"]["version"].as_u64(),
                facts: file["facts"]["items"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default(),
                profile: construct_agent::phone::sync::ProfileRead {
                    nodes: file["facts"]["profile"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default(),
                    details: file["facts"]["details"]
                        .as_object()
                        .map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                        .unwrap_or_default(),
                },
            })
        }

        fn chats(&self) -> Result<Vec<ChatRead>, Reason> {
            let file = self.read()?;
            let text = |chat: &Value, key: &str| chat[key].as_str().unwrap_or_default().to_owned();
            Ok(file["chats"]
                .as_array()
                .map(|chats| {
                    chats
                        .iter()
                        .map(|c| ChatRead {
                            id: text(c, "id"),
                            title: text(c, "title"),
                            started: text(c, "started"),
                            origin: origin_of(c),
                            deleted: c["deleted_at"].as_str().map(str::to_owned),
                            items: c["items"].as_array().cloned().unwrap_or_default(),
                        })
                        .collect()
                })
                .unwrap_or_default())
        }

        /// Stores the turns of a push in the file with the rules of the agent: after the last item the phone
        /// had seen, or in a fork when the computer holds items after it; nothing for a chat that was deleted.
        fn take_chat(&self, push: &Push, _erased: &dyn Fn() -> bool) -> Result<Taken, Reason> {
            if !valid_id(&push.id) || push.turns.is_empty() {
                return Err("invalid chat");
            }
            let mut file = self.read()?;
            let held = position(&file, &push.id).map(|at| file["chats"][at].clone());
            if held.as_ref().is_some_and(deleted) {
                return Ok(Taken {
                    id: push.id.clone(),
                    forked: false,
                    added: 0,
                    deleted: true,
                });
            }
            let stored = held
                .as_ref()
                .and_then(|chat| chat["items"].as_array().cloned())
                .unwrap_or_default();
            let from = after_seen(&stored, push.seen.as_deref())?;
            let turns: Vec<Value> = push.turns.iter().map(message).collect();
            let unseen = stored.get(from..).unwrap_or_default();
            let matched = unseen
                .iter()
                .zip(&turns)
                .take_while(|(item, turn)| same(item, turn))
                .count();
            if matched == turns.len() {
                return Ok(Taken {
                    id: push.id.clone(),
                    forked: false,
                    added: 0,
                    deleted: false,
                });
            }
            if file["chats"].is_null() {
                file["chats"] = json!([]);
            }
            let chats = file["chats"].as_array_mut().ok_or("chats unavailable")?;
            let forked = unseen.len() > matched;
            let (id, chat) = if forked {
                let id = fork_id(push).ok_or("invalid chat")?;
                // A push that is sent again finds its fork made (or deleted), and makes no second one.
                if let Some(made) = chats.iter().find(|chat| chat["id"] == id) {
                    return Ok(Taken {
                        deleted: deleted(made),
                        id,
                        forked,
                        added: 0,
                    });
                }
                let earlier = stored.get(..from).unwrap_or_default();
                let started = earlier.first().map_or(push.turns[0].time.as_str(), |item| {
                    item["time"].as_str().unwrap_or_default()
                });
                let mut items = earlier.to_vec();
                items.extend(turns.iter().cloned());
                let chat = json!({
                    "id": id,
                    "title": held.as_ref().and_then(|c| c["title"].as_str()).unwrap_or_default(),
                    "started": started,
                    "origin": CONTINUED,
                    "items": items,
                });
                (id, chat)
            } else {
                let mut items = stored;
                items.extend(turns.iter().skip(matched).cloned());
                let chat = match held {
                    Some(mut chat) => {
                        chat["items"] = Value::Array(items);
                        chat
                    }
                    None => json!({
                        "id": push.id,
                        "title": title_of(&turns),
                        "started": push.turns[0].time,
                        "origin": PHONE,
                        "items": items,
                    }),
                };
                (push.id.clone(), chat)
            };
            let added = turns.len() - if forked { 0 } else { matched };
            match chats.iter().position(|c| c["id"] == id) {
                Some(at) => chats[at] = chat,
                None => chats.insert(0, chat),
            }
            self.write(&file)?;
            Ok(Taken {
                id,
                forked,
                added,
                deleted: false,
            })
        }

        /// Marks the chat deleted at the time the phone gave; a chat that is not in the file gets a mark of its own,
        /// and a chat that is marked already is left as it is.
        fn delete_chat(
            &self,
            id: &str,
            time: &str,
            _erased: &dyn Fn() -> bool,
        ) -> Result<(), Reason> {
            if !valid_id(id) {
                return Err("invalid chat");
            }
            let mut file = self.read()?;
            match position(&file, id) {
                Some(at) if deleted(&file["chats"][at]) => return Ok(()),
                Some(at) => file["chats"][at]["deleted_at"] = Value::String(time.to_owned()),
                None => {
                    if file["chats"].is_null() {
                        file["chats"] = json!([]);
                    }
                    let chats = file["chats"].as_array_mut().ok_or("chats unavailable")?;
                    chats.insert(
                        0,
                        json!({ "id": id, "title": "", "started": time, "deleted_at": time, "items": [] }),
                    );
                }
            }
            self.write(&file)
        }

        fn suggestions(&self) -> Result<Vec<Value>, Reason> {
            let mut file = self.read()?;
            let listed = file["suggestions"]
                .as_array_mut()
                .ok_or("suggestions unavailable")?;
            Ok(listed
                .iter_mut()
                .map(|suggestion| sent(suggestion.take()))
                .collect())
        }

        fn suggestion_steps(&self, id: &str, after: u64) -> Result<Steps, Reason> {
            let file = self.read()?;
            let suggestion = file["suggestions"]
                .as_array()
                .ok_or("suggestions unavailable")?
                .iter()
                .find(|s| s["id"] == id)
                .ok_or("no open suggestion")?;
            let entries: Vec<Entry> = suggestion[STEPS]
                .as_array()
                .into_iter()
                .flatten()
                .zip(1..)
                .map(|(step, seq)| Entry {
                    seq,
                    kind: match step["kind"].as_str() {
                        Some("reply") => Kind::Reply,
                        Some("text") => Kind::Text,
                        _ => Kind::Tool,
                    },
                    text: step["text"].as_str().unwrap_or_default().to_owned(),
                })
                .collect();
            Ok(Steps {
                running: suggestion["run"]["status"] == "running",
                page: Page {
                    session: format!("session-{id}"),
                    last: entries.last().map_or(0, |e| e.seq),
                    entries: entries.into_iter().filter(|e| e.seq > after).collect(),
                },
            })
        }

        /// Does what the phone asked in the file, with the rules of the agent: a suggestion that is dismissed, or
        /// closed with nothing done, is in no list any more.
        fn act_on_suggestion(&self, asked: &Asked<'_>) -> Result<Option<Value>, Reason> {
            let (id, act) = (asked.id, asked.act);
            let mut file = self.read()?;
            let listed = file["suggestions"]
                .as_array_mut()
                .ok_or("suggestions unavailable")?;
            let at = listed
                .iter()
                .position(|s| {
                    let done = asked.press.is_some_and(|p| has_press(&s[PRESSES], p));
                    s["id"] == id && (done || s["state"] == "open" || matches!(act, Act::Reply(_)))
                })
                .ok_or("no open suggestion")?;
            let suggestion = &mut listed[at];
            if let Some(press) = asked.press {
                if has_press(&suggestion[PRESSES], press) {
                    return Ok(Some(sent(suggestion.clone())));
                }
                if act == Act::Run("add_item") && has_option(suggestion, "add_item") {
                    if has_press(&suggestion[NOT_KEPT], press) {
                        return Err("not kept");
                    }
                    if !has_press(&suggestion[ADDING], press) {
                        keep_press(suggestion, ADDING, press)?;
                        self.write(&file)?;
                    }
                    return Err("adding");
                }
            }
            let status = suggestion["run"]["status"].as_str().unwrap_or_default();
            match act {
                Act::Close if status == "done" => suggestion["state"] = json!("closed"),
                Act::Close | Act::Dismiss => {
                    listed.remove(at);
                    self.write(&file)?;
                    return Ok(None);
                }
                Act::Run(_) | Act::Instruct(_) | Act::Reply(_) if status == "running" => {
                    return Err("busy");
                }
                Act::Run(_) | Act::Instruct(_) if status == "done" => return Err("finished"),
                Act::Run(option) if !has_option(suggestion, option) => return Err("no run"),
                Act::Instruct(_) if !takes_words(suggestion) => return Err("has option"),
                Act::Run(_) | Act::Instruct(_) if suggestion[NO_FOLDER] == true => {
                    return Err("no folder");
                }
                Act::Reply(_) if !matches!(status, "done" | "failed") => {
                    return Err("no run to reply to");
                }
                Act::Reply(_) => {
                    suggestion["run"]["status"] = json!("running");
                    if suggestion[STEPS].is_null() {
                        suggestion[STEPS] = json!([]);
                    }
                    let steps = suggestion[STEPS].as_array_mut();
                    steps
                        .ok_or("suggestions unavailable")?
                        .push(json!({ "kind": "reply" }));
                }
                Act::Run(_) | Act::Instruct(_) => {
                    let option = match act {
                        Act::Run(option) => option,
                        _ => "instruct",
                    };
                    suggestion["run"] = json!({
                        "status": "running", "option": option, "message": "", "skills": [], "began": true,
                    });
                }
            }
            if let Some(press) = asked.press {
                keep_press(suggestion, PRESSES, press)?;
            }
            let item = sent(suggestion.clone());
            self.write(&file)?;
            Ok(Some(item))
        }

        fn document(&self) -> Result<Option<Value>, Reason> {
            let file = self.read()?;
            Ok(Some(match &file["document"] {
                Value::Null => construct_agent::dashboard::default_activity(),
                document => document.clone(),
            }))
        }

        fn activity(&self, _: Source) -> Result<Activity, Reason> {
            let file = self.read()?;
            let text = |s: &Value, key: &str| s[key].as_str().unwrap_or_default().to_owned();
            Ok(file["sessions"]
                .as_array()
                .map(|sessions| {
                    sessions
                        .iter()
                        .map(|s| SessionMinutes {
                            tasks: Vec::new(),
                            tool: text(s, "tool"),
                            session: text(s, "session"),
                            project: text(s, "project"),
                            ticket: text(s, "ticket"),
                            ticket_url: String::new(),
                            unattended: s["unattended"].as_bool().unwrap_or(false),
                            area: text(s, "area"),
                            collection: text(s, "collection"),
                            minutes: s["minutes"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(|m| minute_number(m.as_str()?))
                                .collect(),
                        })
                        .collect::<Vec<_>>()
                        .into()
                })
                .unwrap_or_default())
        }
    }

    fn calendar(data: &FileData) -> Arc<dyn construct_agent::phone::sync::Calendar> {
        let zone = data
            .read()
            .ok()
            .and_then(|f| f["zone"].as_str().map(str::to_owned));
        match zone.and_then(|z| z.parse::<chrono_tz::Tz>().ok().map(|tz| (tz, z))) {
            Some((tz, name)) => Arc::new(Zone(tz, name)),
            None => local_calendar(),
        }
    }

    fn usage() -> ! {
        eprintln!(
            "usage: phone_pairing [--dir DIR] [--bind ADDR] [--host IP] [--minutes N] [--data FILE] [--control]"
        );
        std::process::exit(2);
    }

    pub async fn run() {
        let mut dir: Option<PathBuf> = None;
        let mut bind: SocketAddr = ([0, 0, 0, 0], 0).into();
        let mut host: Option<IpAddr> = None;
        let mut minutes: u64 = 5;
        let mut control = false;
        let mut data: Option<PathBuf> = None;
        let mut args = std::env::args().skip(1);
        while let Some(flag) = args.next() {
            if flag == "--control" {
                control = true;
                continue;
            }
            let Some(value) = args.next() else { usage() };
            match flag.as_str() {
                "--dir" => dir = Some(PathBuf::from(value)),
                "--bind" => bind = value.parse().unwrap_or_else(|_| usage()),
                "--host" => host = Some(value.parse().unwrap_or_else(|_| usage())),
                "--data" => data = Some(PathBuf::from(value)),
                "--minutes" => minutes = value.parse().unwrap_or_else(|_| usage()),
                _ => usage(),
            }
        }
        let dir = dir.unwrap_or_else(|| {
            std::env::temp_dir().join(format!("construct-phone-{}", std::process::id()))
        });
        let host = match host.map_or_else(lan_address, Ok) {
            Ok(host) => host,
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        };
        let service = match Service::start(dir.clone(), bind, Some(host)).await {
            Ok(service) => service,
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        };
        if let Some(file) = data {
            let notes = Notes(FileData(file.clone()));
            let file = FileData(file);
            let zone = calendar(&file);
            let engine = Engine::new(Arc::new(file), zone).with_type(Arc::new(notes));
            service.set_sync(Arc::new(engine)).await;
        }
        let offer = match service
            .open_pairing(Duration::from_secs(minutes * 60))
            .await
        {
            Ok(offer) => offer,
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        };
        println!("payload: {}", offer.payload);
        println!("address: {}", offer.address);
        println!("code: {}", offer.code);
        println!("fingerprint: {}", offer.fingerprint);
        println!("dir: {}", dir.display());
        println!("ready");
        let _ = std::io::stdout().flush();
        if control {
            tokio::select! {
                () = commands(&service) => {},
                _ = tokio::signal::ctrl_c() => {},
            }
        } else {
            let _ = tokio::signal::ctrl_c().await;
        }
        service.stop().await;
    }

    async fn commands(service: &Service) {
        let (send, mut receive) = tokio::sync::mpsc::channel(1);
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                if send.blocking_send(line).is_err() {
                    break;
                }
            }
        });
        while let Some(line) = receive.recv().await {
            match line.as_str() {
                "unpair" => {
                    let mut removed = true;
                    for phone in service.phones() {
                        removed &= service.unpair(&phone.id).await == Ok(true);
                    }
                    println!("{}", if removed { "unpaired" } else { "unpair failed" });
                    let _ = std::io::stdout().flush();
                }
                "erase" => {
                    let told = service.reset_phones().is_ok();
                    println!("{}", if told { "erased" } else { "erase failed" });
                    let _ = std::io::stdout().flush();
                }
                "stop" => break,
                _ => {}
            }
        }
    }
}

#[cfg(unix)]
#[tokio::main]
async fn main() {
    unix::run().await;
}

#[cfg(not(unix))]
fn main() {
    eprintln!("the phone endpoint runs on macOS and Linux");
}
