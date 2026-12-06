//! Who the person is: the names the finder is told, and what the host checks its answer against.
//! A request is kept when it asks the person, and an idea when it is the person's own.

use std::collections::HashSet;

/// The names of the computer's user: the login and the name of the home folder.
#[must_use]
pub fn computer_user() -> Vec<String> {
    ["USER", "LOGNAME"]
        .iter()
        .filter_map(|key| std::env::var(key).ok())
        .chain(
            std::env::home_dir()
                .and_then(|home| home.file_name().map(|n| n.to_string_lossy().into_owned())),
        )
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .collect()
}

/// Every name the person goes by: the profile's, then the computer user's, none twice.
pub(super) fn names(profile: Vec<String>, user: &[String]) -> Vec<String> {
    let mut names = profile;
    for name in user {
        if !names.contains(name) {
            names.push(name.clone());
        }
    }
    names
}

/// The lower case words of a name: a mention (`@anna`) and a name in another order are the same.
fn words(text: &str) -> HashSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Whether `who` is one of the person's `names`, or a part of one (a first name of a full name),
/// in any order. Nobody is named by nothing, and "you" names no one: the finder is told to give
/// the name as it was listed.
pub(super) fn is_named(names: &[String], who: &str) -> bool {
    let wanted = words(who);
    !wanted.is_empty() && names.iter().any(|name| wanted.is_subset(&words(name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_matched_by_its_words_in_any_order_and_never_by_you() {
        let names = vec!["Yehor Komarov".to_owned(), "geoolekom".to_owned()];
        assert!(is_named(&names, "Yehor Komarov"));
        assert!(is_named(&names, "Yehor"));
        assert!(is_named(&names, "@yehor"));
        assert!(is_named(&names, "Komarov, Yehor"));
        assert!(is_named(&names, "geoolekom"));
        assert!(!is_named(&names, "Yehor Petrov"));
        assert!(!is_named(&names, "Anna"));
        assert!(!is_named(&names, "you"));
        assert!(!is_named(&names, ""));
        assert!(!is_named(&[], "Yehor"));
    }

    #[test]
    fn the_names_of_the_profile_come_first_and_none_is_twice() {
        let user = vec!["geoolekom".to_owned(), "Yehor".to_owned()];
        assert_eq!(
            names(vec!["Yehor".to_owned()], &user),
            ["Yehor", "geoolekom"]
        );
    }
}
