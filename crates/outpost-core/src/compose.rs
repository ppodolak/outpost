//! Help desk reply headers (ADR-0010): the `To:`/`Cc:`/`Bcc:` block at the
//! top of an `$EDITOR` reply, and who a reply or reply-all goes to.

use crate::model::Ticket;

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Recipients {
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
}

fn norm(addr: &str) -> String {
    // "Jan <jan@acme.io>" → "jan@acme.io"
    let a = addr.trim();
    let a = a
        .rsplit_once('<')
        .map(|(_, r)| r.trim_end_matches('>'))
        .unwrap_or(a);
    a.trim().to_lowercase()
}

fn push_unique(list: &mut Vec<String>, addr: &str, skip: &[String]) {
    let a = norm(addr);
    if !a.is_empty() && !list.iter().any(|x| norm(x) == a) && !skip.iter().any(|s| norm(s) == a) {
        list.push(addr.trim().to_owned());
    }
}

/// Who a reply goes to: the sender of the last incoming email (or the
/// customer). With `all`, everyone else on that email goes to Cc, except our
/// own inbox address.
pub fn reply_recipients(t: &Ticket, all: bool) -> Recipients {
    let last_in = t
        .messages
        .iter()
        .rev()
        .find(|m| !m.note && !m.from.is_empty() && m.from != "you" && !m.outgoing);
    let mut r = Recipients::default();
    let from = last_in
        .map(|m| m.from.clone())
        .filter(|f| f.contains('@'))
        .unwrap_or_else(|| t.customer.clone());
    push_unique(&mut r.to, &from, &[]);
    if all && let Some(m) = last_in {
        let skip: Vec<String> = [t.inbox.clone()].into_iter().chain(r.to.clone()).collect();
        for a in m.to.iter().chain(&m.cc) {
            push_unique(&mut r.cc, a, &skip);
        }
    }
    r
}

/// The text the editor opens with.
pub fn header_template(r: &Recipients, body: &str) -> String {
    format!(
        "To: {}\nCc: {}\nBcc: {}\n# Recipients are comma-separated. Write the reply below the line.\n---\n{body}",
        r.to.join(", "),
        r.cc.join(", "),
        r.bcc.join(", ")
    )
}

fn split_addrs(v: &str) -> Vec<String> {
    v.split(',')
        .map(str::trim)
        .filter(|a| !a.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Parses an edited reply. Without a `---` line the whole text is the body
/// and the recipients stay as they were.
pub fn parse_reply(text: &str, defaults: &Recipients) -> Result<(Recipients, String), String> {
    // The separator may be the last line when the body was left empty.
    let Some((head, body)) = text
        .split_once("\n---\n")
        .or_else(|| text.strip_suffix("\n---").map(|h| (h, "")))
        .or_else(|| text.strip_prefix("---\n").map(|b| ("", b)))
    else {
        if defaults.to.is_empty() {
            return Err("needs at least one To address".into());
        }
        return Ok((defaults.clone(), text.trim().to_owned()));
    };
    let mut r = Recipients::default();
    for line in head
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let (key, value) = line
            .split_once(':')
            .ok_or_else(|| format!("not a header line: `{line}`"))?;
        let list = match key.trim().to_ascii_lowercase().as_str() {
            "to" => &mut r.to,
            "cc" => &mut r.cc,
            "bcc" => &mut r.bcc,
            other => return Err(format!("unknown header `{other}`; use To, Cc or Bcc")),
        };
        list.extend(split_addrs(value));
    }
    for a in r.to.iter().chain(&r.cc).chain(&r.bcc) {
        let n = norm(a);
        if !n.contains('@')
            || n.contains(char::is_whitespace)
            || n.starts_with('@')
            || n.ends_with('@')
        {
            return Err(format!("`{a}` is not an email address"));
        }
    }
    if r.to.is_empty() {
        return Err("a reply needs at least one To address".into());
    }
    Ok((r, body.trim().to_owned()))
}

/// The editor text for a new email.
pub fn new_email_template(from: &str) -> String {
    format!(
        "From: {from}\nSubject: \n{}",
        header_template(&Recipients::default(), "")
    )
}

/// Parses an edited new email: `From:` and `Subject:` lines, then the reply
/// headers and body. Returns (from, subject, recipients, body).
pub fn parse_new_email(text: &str) -> Result<(String, String, Recipients, String), String> {
    let (mut from, mut subject) = (String::new(), String::new());
    let rest: String = text
        .lines()
        .filter(|l| {
            let lower = l.trim_start().to_ascii_lowercase();
            if let Some(v) = lower.strip_prefix("from:") {
                from = l.trim_start()[l.trim_start().len() - v.len()..]
                    .trim()
                    .to_owned();
                false
            } else if let Some(v) = lower.strip_prefix("subject:") {
                subject = l.trim_start()[l.trim_start().len() - v.len()..]
                    .trim()
                    .to_owned();
                false
            } else {
                true
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    if from.is_empty() {
        return Err("give the inbox to send from on the From: line".into());
    }
    if subject.is_empty() {
        return Err("a new email needs a Subject".into());
    }
    let (r, body) = parse_reply(&rest, &Recipients::default())?;
    Ok((from, subject, r, body))
}

/// Puts an error above the header so the user sees it when the editor reopens.
pub fn with_error(text: &str, error: &str) -> String {
    let rest: String = text
        .lines()
        .skip_while(|l| l.starts_with("# error:"))
        .collect::<Vec<_>>()
        .join("\n");
    format!("# error: {error}\n{rest}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{TicketMessage, TicketStatus};

    fn ticket() -> Ticket {
        let msg = |from: &str, to: &[&str], cc: &[&str]| TicketMessage {
            from: from.into(),
            at: 0,
            body: String::new(),
            note: false,
            outgoing: false,
            to: to.iter().map(|s| (*s).into()).collect(),
            cc: cc.iter().map(|s| (*s).into()).collect(),
            ..Default::default()
        };
        Ticket {
            id: "t".into(),
            inbox: "support@x.io".into(),
            customer: "jan@acme.io".into(),
            subject: "VAT".into(),
            status: TicketStatus::Open,
            waiting_since: 0,
            assignee: None,
            tags: vec![],
            unread: false,
            messages: vec![msg(
                "Jan <jan@acme.io>",
                &["support@x.io", "boss@acme.io"],
                &["Jan@acme.io", "accounts@acme.io"],
            )],
            channel: Default::default(),
        }
    }

    #[test]
    fn new_email_headers() {
        let t = new_email_template("support@x.io")
            .replace("Subject: ", "Subject: Your invoice")
            .replace("To: ", "To: jan@acme.io")
            + "Hello";
        let (from, subject, r, body) = parse_new_email(&t).unwrap();
        assert_eq!(
            (from.as_str(), subject.as_str(), body.as_str()),
            ("support@x.io", "Your invoice", "Hello")
        );
        assert_eq!(r.to, vec!["jan@acme.io"]);
        assert!(parse_new_email(&new_email_template("support@x.io")).is_err());
    }

    #[test]
    fn empty_body_keeps_the_header_out_of_the_body() {
        let r = Recipients {
            to: vec!["a@b.io".into()],
            ..Default::default()
        };
        let text = header_template(&r, "").trim_end_matches('\n').to_owned();
        assert_eq!(parse_reply(&text, &r).unwrap(), (r.clone(), String::new()));
        let empty = header_template(&Recipients::default(), "")
            .trim_end_matches('\n')
            .to_owned();
        assert!(parse_reply(&empty, &Recipients::default()).is_err());
        assert!(parse_reply("just text", &Recipients::default()).is_err());
    }

    #[test]
    fn reply_and_reply_all_recipients() {
        let t = ticket();
        assert_eq!(
            reply_recipients(&t, false),
            Recipients {
                to: vec!["Jan <jan@acme.io>".into()],
                ..Default::default()
            }
        );
        let all = reply_recipients(&t, true);
        assert_eq!(
            all.cc,
            vec!["boss@acme.io".to_owned(), "accounts@acme.io".to_owned()],
            "inbox and sender left out"
        );
    }

    #[test]
    fn header_round_trip_and_errors() {
        let r = Recipients {
            to: vec!["jan@acme.io".into()],
            cc: vec!["a@b.io".into()],
            bcc: vec![],
        };
        let text = header_template(&r, "Hello");
        assert_eq!(parse_reply(&text, &r).unwrap(), (r.clone(), "Hello".into()));
        let edited = text.replace("Cc: a@b.io", "Cc: a@b.io, c@d.io");
        assert_eq!(
            parse_reply(&edited, &r).unwrap().0.cc,
            vec!["a@b.io".to_owned(), "c@d.io".to_owned()]
        );
        assert!(
            parse_reply(&text.replace("To: jan@acme.io", "To:"), &r)
                .unwrap_err()
                .contains("at least one To")
        );
        assert!(
            parse_reply(&text.replace("a@b.io", "not-an-address"), &r)
                .unwrap_err()
                .contains("not an email")
        );
        assert!(
            parse_reply(&text.replace("Bcc:", "Subject: hi"), &r)
                .unwrap_err()
                .contains("unknown header")
        );
        // No separator: all body, recipients unchanged.
        assert_eq!(
            parse_reply("just text", &r).unwrap(),
            (r.clone(), "just text".into())
        );
        assert!(with_error(&with_error(&text, "one"), "two").starts_with("# error: two\nTo:"));
    }
}
