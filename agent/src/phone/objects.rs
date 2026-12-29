//! The objects of the sync, of any type: the commands `sync-objects` and `sync-put` (from format 8).
//!
//! Every kind of thing that goes between the computer and a phone this way is a GTS type with a version, as the
//! dashboards are. An object is `{"type": "<type id>", "id": "<id>", "body": {...}}`: the type says what the body is, and
//! the id is the object's own among the ones of its type. This module knows no type. A type is a [`Collection`] given to
//! the engine (see [`super::sync::Engine::with_type`]), and a new one changes nothing here.
//!
//! **Check.** `sync-check` has `"types": {"<type id>": "<token>"}` with each type a phone can read. As the tokens of the
//! older commands, a token changes when the objects of its type do, and it is `null` while they cannot be read. A phone
//! reads the types it knows and skips the others, so a new type, or a new version of one, breaks no older phone.
//!
//! **Read.** `{"cmd": "sync-objects", "type", "of"?, "after"?, "token"?}` answers a page as the older commands do (see
//! [`super::sync`]), and its items are objects. An object that does not fit a line has the body `{"cut": true}`; a type with
//! big bodies cuts them itself, so that a phone has something to show. The answer of a write does the same.
//!
//! A type whose objects belong to objects of another type (the lines of a chat) is asked with `"of": "<id>"`, the id of
//! the one they belong to. It is not in the check: a phone reads it when it reads what it belongs to, and holds it to the
//! token of that. Types that are read together (a thing of the Memory and the links between them) have one token, and the
//! check has it for one of them only. Objects that take long to make (the numbers of the dashboard) are made page by page,
//! so a page may have none and still say where the next one starts.
//!
//! **Write.** `{"cmd": "sync-put", "type", "id", "body"}` gives the computer one object. The answer is `{"ok": true,
//! "format", "type", "id", "object"}`: the object that is so because of it, which may be of another type (an action on a
//! suggestion answers the suggestion), with its body in `object`, or `null` when there is none any more. An object sent
//! again (the phone lost the answer) has the same id, and a type sees to it that it is not done twice.
//!
//! **Errors**, each `{"error": "<reason>"}`, with nothing changed: `invalid sync request`, `erasing`, `unknown type`, `not
//! listed` (the type is only sent to the computer, or `of` has to be there, or not to be), `read only` (it is only read),
//! and the reasons of the type. No error and no log has a text of an object.

use std::sync::Arc;

use serde_json::{Map, Value, json};

use super::sync::{FORMAT, ITEM_MAX, Reason, answer, begin_write, failure, page_of};

/// The most characters of the id of an object.
pub const ID_MAX: usize = 200;

/// The most bytes of an object with its type and id. The line of a page has room for it.
const OBJECT_MAX: usize = ITEM_MAX + 1024;

/// One object of a type: its id, and what it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Object {
    pub id: String,
    pub body: Value,
}

/// Every object of a type, with the token that stands for them.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub token: String,
    pub objects: Vec<Object>,
}

/// A page of the objects of a type, with the token that stands for all of them, and where the next page starts.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectPage {
    pub token: String,
    pub objects: Vec<Object>,
    pub next: Option<usize>,
}

/// What is so because the computer took an object: the object of `type_id` with this `id`, or `None` when there is none.
#[derive(Clone, Debug, PartialEq)]
pub struct Taken {
    pub type_id: String,
    pub id: String,
    pub object: Option<Value>,
}

/// One type of the sync: how its objects are read, and how one that comes from a phone is taken.
pub trait Collection: Send + Sync {
    /// The GTS id of the type, with its version.
    fn type_id(&self) -> &str;

    /// The token of the objects for the check, without reading them when it can be had without; `None` for a type that is
    /// not in the check. A type that is read with another, and has its token, is not in the check but has a list.
    ///
    /// The inner error is a fixed reason why they cannot be read now.
    fn token(&self) -> Option<Result<String, Reason>> {
        Some(self.list()?.map(|listed| listed.token))
    }

    /// Every object, in the order a phone shows them; `None` for a type that only comes from a phone, and for one that is
    /// read with [`Self::list_of`].
    ///
    /// The inner error is a fixed reason why they cannot be read now.
    fn list(&self) -> Option<Result<Listed, Reason>>;

    /// The objects from the position `after`, for a type whose objects take long to make and are made as they are asked; its
    /// [`Self::list`] is `None`. The page ends before the line is full, and in the time a phone waits for one. Nothing has to
    /// be made when `token` is another than the token now: only the token is told then.
    ///
    /// The inner error is a fixed reason why they cannot be read now.
    fn page(&self, _after: usize, _token: Option<&str>) -> Option<Result<ObjectPage, Reason>> {
        None
    }

    /// Every object that belongs to `owner`, for a type that is read this way; its [`Self::list`] is `None`.
    ///
    /// The inner error is a fixed reason: there is no such owner, or they cannot be read now.
    fn list_of(&self, _owner: &str) -> Option<Result<Listed, Reason>> {
        None
    }

    /// Takes the object `id` a phone sent. `erased` is asked once what is written is held, and nothing is written when it
    /// says yes (see `manage::Manager::erasures`).
    ///
    /// # Errors
    /// With a fixed reason when nothing was done; `read only` for a type a phone does not write.
    fn take(&self, _id: &str, _body: &Value, _erased: &dyn Fn() -> bool) -> Result<Taken, Reason> {
        Err("read only")
    }
}

/// The types an engine has.
#[derive(Default)]
pub(super) struct Types(Vec<Arc<dyn Collection>>);

impl Types {
    pub(super) fn add(&mut self, collection: Arc<dyn Collection>) {
        self.0.push(collection);
    }

    fn get(&self, type_id: &str) -> Result<&dyn Collection, Reason> {
        self.0
            .iter()
            .find(|collection| collection.type_id() == type_id)
            .map(AsRef::as_ref)
            .ok_or("unknown type")
    }

    /// The token of each type a phone can read, `null` for one that cannot be read now.
    pub(super) fn tokens(&self) -> Map<String, Value> {
        self.0
            .iter()
            .filter_map(|collection| {
                let token = collection.token()?.map_or(Value::Null, Value::String);
                Some((collection.type_id().to_owned(), token))
            })
            .collect()
    }

    fn page(&self, asked: &Asked<'_>) -> Result<Value, Reason> {
        let collection = self.get(asked.type_id)?;
        let items = |objects: Vec<Object>| -> Vec<Value> {
            let wrap = |object| wrapped(asked.type_id, object);
            objects.into_iter().map(wrap).collect()
        };
        let listed = match asked.owner {
            Some(owner) => collection.list_of(owner),
            None => match collection.page(asked.after, asked.token) {
                Some(page) => {
                    let page = page?;
                    return Ok(answer(&page.token, &items(page.objects), page.next));
                }
                None => collection.list(),
            },
        };
        let listed = listed.unwrap_or(Err("not listed"))?;
        Ok(page_of(&listed.token, &items(listed.objects), asked.after))
    }

    /// Answers `sync-objects`.
    pub(super) fn read(&self, erasing: bool, request: &Value) -> Value {
        let Some(asked) = read_request(request) else {
            return failure("invalid sync request");
        };
        if erasing {
            return failure("erasing");
        }
        self.page(&asked).unwrap_or_else(failure)
    }

    /// Answers `sync-put`.
    pub(super) fn put(
        &self,
        erasing: &dyn Fn() -> bool,
        erasures: &dyn Fn() -> u64,
        request: &Value,
    ) -> Value {
        let Some((type_id, id, body)) = put_request(request) else {
            return failure("invalid sync request");
        };
        let taken = begin_write(erasing, erasures)
            .and_then(|erased| self.get(type_id)?.take(id, body, &erased));
        match taken {
            Ok(Taken {
                type_id,
                id,
                object,
            }) => {
                let now = object.map(|body| {
                    let id = id.clone();
                    wrapped(&type_id, Object { id, body })["body"].take()
                });
                json!({"ok": true, "format": FORMAT, "type": type_id, "id": id, "object": now})
            }
            Err(reason) => failure(reason),
        }
    }
}

/// The object as it goes in a line.
pub(super) fn wrapped(type_id: &str, object: Object) -> Value {
    let Object { id, body } = object;
    let item = json!({ "type": type_id, "id": id, "body": body });
    if item.to_string().len() <= OBJECT_MAX {
        return item;
    }
    json!({ "type": type_id, "id": id, "body": { "cut": true } })
}

/// What a `sync-objects` asks for; the engine compares the token with the one of the page.
struct Asked<'a> {
    type_id: &'a str,
    owner: Option<&'a str>,
    after: usize,
    token: Option<&'a str>,
}

fn read_request(request: &Value) -> Option<Asked<'_>> {
    let object = only(request, &["cmd", "type", "of", "after", "token"])?;
    let owner = match object.get("of") {
        None => None,
        Some(of) => Some(of.as_str().filter(|of| !of.is_empty())?),
    };
    let after = match object.get("after") {
        None | Some(Value::Null) => 0,
        Some(after) => usize::try_from(after.as_u64()?).ok()?,
    };
    let token = match object.get("token") {
        None | Some(Value::Null) => None,
        Some(token) => Some(token.as_str()?),
    };
    Some(Asked {
        type_id: object.get("type")?.as_str()?,
        owner,
        after,
        token,
    })
}

fn put_request(request: &Value) -> Option<(&str, &str, &Value)> {
    let object = only(request, &["cmd", "type", "id", "body"])?;
    let id = object.get("id")?.as_str()?;
    if id.trim().is_empty() || id.chars().count() > ID_MAX {
        return None;
    }
    let body = object.get("body").filter(|body| body.is_object())?;
    Some((object.get("type")?.as_str()?, id, body))
}

/// The request, when it has no other keys than `keys`.
fn only<'a>(request: &'a Value, keys: &[&str]) -> Option<&'a Map<String, Value>> {
    let object = request.as_object()?;
    object
        .keys()
        .all(|key| keys.contains(&key.as_str()))
        .then_some(object)
}
