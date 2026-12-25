//! The page a run leaves: the layout as it was before the run, with the hidden projects and the
//! names of the projects the session chose.
//!
//! The session writes the whole file, but the layout is not its to choose: the widgets, their
//! places, the period and everything else but the hidden projects and the names stay as they were.
//! Of those two, what the person changed themselves is kept too. That is what differs from the
//! dashboard the last finished run left (the baseline). Before a first run there is none, and
//! every project that is hidden or named on the page is the person's: the default dashboard has
//! none.

use serde_json::{Map, Value, json};

use crate::dashboard::{default_activity, validate_activity};

/// The hidden projects and the names of a document, as its payload keeps them.
fn marks(document: &Value) -> (Vec<Value>, Map<String, Value>) {
    let payload = document.get("payload");
    let hidden = payload
        .and_then(|p| p.get("hidden_projects"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let names = payload
        .and_then(|p| p.get("project_names"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    (hidden, names)
}

/// Puts the person's hidden and shown projects and names into `payload`.
fn keep_marks(payload: &mut Map<String, Value>, now: &Value, base: &Value) -> Option<()> {
    let ((hidden_now, names_now), (hidden_base, names_base)) = (marks(now), marks(base));
    let hidden = payload
        .entry("hidden_projects")
        .or_insert_with(|| json!([]))
        .as_array_mut()?;
    for project in &hidden_now {
        if !hidden_base.contains(project) && !hidden.contains(project) {
            hidden.push(project.clone());
        }
    }
    hidden.retain(|project| !hidden_base.contains(project) || hidden_now.contains(project));
    let names = payload
        .entry("project_names")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()?;
    for (project, name) in &names_now {
        if names_base.get(project) != Some(name) {
            names.insert(project.clone(), name.clone());
        }
    }
    for project in names_base.keys() {
        if !names_now.contains_key(project) {
            names.remove(project);
        }
    }
    Some(())
}

/// The page a run leaves. `now` is the dashboard as it was when the run began, `baseline` the one
/// the last run left and `after` the one the session wrote.
///
/// It is `now` with the hidden projects and the names of `after`, and with what the person changed
/// of these since `baseline`: a project they hid stays hidden, one they showed again stays shown,
/// and a name they gave or took away stays so. When `now` is missing or is no dashboard, the page
/// starts from the default one.
pub(super) fn page(now: Option<&str>, baseline: Option<&str>, after: &Value) -> Value {
    let parsed = |text: &str| serde_json::from_str::<Value>(text).ok();
    let now = now.and_then(parsed);
    let mut page = now
        .clone()
        .filter(|now| validate_activity(now).is_ok())
        .unwrap_or_else(default_activity);
    let (hidden, names) = marks(after);
    page["payload"]["hidden_projects"] = json!(hidden);
    page["payload"]["project_names"] = Value::Object(names);
    // A page that does not pass its type can still say which projects the person hid.
    let Some(now) = now.filter(|now| now.get("payload").is_some()) else {
        return page;
    };
    let base = baseline.and_then(parsed).unwrap_or_default();
    let mut kept = page.clone();
    let done = kept["payload"]
        .as_object_mut()
        .and_then(|payload| keep_marks(payload, &now, &base));
    if done.is_some() && validate_activity(&kept).is_ok() {
        kept
    } else {
        page
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The default page with these hidden projects and names.
    fn document(hidden: &[&str], names: &Value) -> Value {
        let mut document = default_activity();
        document["payload"]["hidden_projects"] = json!(hidden);
        document["payload"]["project_names"] = names.clone();
        document
    }

    #[test]
    fn what_the_person_changed_since_the_last_run_is_put_back() {
        let baseline = document(&["/w/lab"], &json!({ "/w/shop": "PLAT" })).to_string();
        // The person hid the blog, showed the lab again, named the shop, and named the blog.
        let now = document(
            &["/w/blog"],
            &json!({ "/w/shop": "My shop", "/w/blog": "Blog" }),
        );
        let after = document(&["/w/lab", "/w/old"], &json!({ "/w/shop": "PLAT" }));
        assert_eq!(
            page(Some(&now.to_string()), Some(&baseline), &after),
            document(
                &["/w/old", "/w/blog"],
                &json!({ "/w/shop": "My shop", "/w/blog": "Blog" })
            )
        );
    }

    #[test]
    fn a_name_the_session_gave_last_time_is_the_sessions_to_change() {
        let baseline = document(&[], &json!({ "/w/shop": "PLAT" })).to_string();
        let after = document(&[], &json!({ "/w/shop": "Shop again" }));
        assert_eq!(page(Some(&baseline), Some(&baseline), &after), after);
    }

    #[test]
    fn without_a_baseline_every_hidden_project_and_name_is_the_persons() {
        let now = document(&["/w/lab"], &json!({ "/w/shop": "My shop" }));
        let after = document(&[], &json!({}));
        assert_eq!(page(Some(&now.to_string()), None, &after), now);
    }

    #[test]
    fn the_layout_is_the_one_before_the_run() {
        let widget = |id: &str, row: u32| {
            json!({ "id": id, "kind": "total",
                "position": { "column": 0, "row": row, "width": 12, "height": 2 } })
        };
        // The last run left `a` and `b`; the person moved `b`, and the session writes a page of
        // its own.
        let mut baseline = document(&[], &json!({}));
        baseline["payload"]["widgets"] = json!([widget("a", 0), widget("b", 2)]);
        let mut now = baseline.clone();
        now["payload"]["widgets"] = json!([widget("a", 0), widget("b", 9)]);
        let mut after = document(&["/w/lab"], &json!({}));
        after["title"] = json!("My work");
        after["payload"]["period"] = json!("last_7_days");
        after["payload"]["widgets"] = json!([widget("a", 4), widget("new", 0)]);
        let mut expected = now.clone();
        expected["payload"]["hidden_projects"] = json!(["/w/lab"]);
        assert_eq!(
            page(Some(&now.to_string()), Some(&baseline.to_string()), &after),
            expected
        );
    }

    #[test]
    fn a_page_that_is_no_dashboard_gives_the_default_layout_and_keeps_what_the_person_hid() {
        let after = document(&["/w/old"], &json!({}));
        assert_eq!(page(None, None, &after), after);
        assert_eq!(page(Some("not json"), None, &after), after);
        let mut broken = document(&["/w/lab"], &json!({}));
        broken["payload"]["widgets"] = json!("none");
        assert_eq!(
            page(Some(&broken.to_string()), None, &after),
            document(&["/w/old", "/w/lab"], &json!({}))
        );
        // What it hides is no list of projects: the page is the session's marks alone.
        broken["payload"]["hidden_projects"] = json!([7]);
        assert_eq!(page(Some(&broken.to_string()), None, &after), after);
    }
}
