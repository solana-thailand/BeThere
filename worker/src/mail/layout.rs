//! One house style for every BeThere mail, rendered twice from the same data:
//! an HTML body for clients that show it and a plain-text body that carries
//! every word and link the HTML does (`multipart/alternative`).
//!
//! Email HTML is not web HTML: no `<style>` block survives every client, so the
//! styles are inline; layout is tables, 600 px wide; no web fonts or images
//! (often blocked, and an image-only header reads as empty). Colours are the
//! Night Edition palette (`frontend-leptos/styles/style-01-core.css`), checked
//! for contrast: every text colour is at least 4.5:1 on what it sits on. White
//! on the brand orange is only 3.07:1, so the button carries ink text (4.89:1).

/// Brand colours, named for their role in the mail.
mod palette {
    pub const PAGE: &str = "#ede7d6"; // --paper
    pub const CARD: &str = "#fffdf8";
    pub const STUB: &str = "#f6f1e4";
    pub const STUB_EDGE: &str = "#ddd7c2"; // --paper-dim
    pub const INK: &str = "#1e2447"; // --paper-ink
    pub const MUTED: &str = "#5b6080";
    pub const NIGHT: &str = "#12152a"; // --bg-primary
    pub const NIGHT_TEXT: &str = "#ede7d6";
    pub const ACCENT: &str = "#ff5c39"; // --accent
}

const FONT: &str = "Inter,'Anuphan','Noto Sans Thai',-apple-system,'Segoe UI',Roboto,'Helvetica Neue',Arial,sans-serif";

/// The small coloured label above the title: what kind of news this is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Info,
    Success,
    Attention,
    Done,
}

impl Tone {
    /// (text colour, background) — text ≥ 4.5:1 on its tint.
    fn colours(self) -> (&'static str, &'static str) {
        match self {
            Tone::Info => ("#1e4fa8", "#e3ebfb"),
            Tone::Success => ("#1f6b45", "#dff3e7"),
            Tone::Attention => ("#9a3412", "#fde7dc"),
            Tone::Done => ("#4b4f6a", "#ebe8f2"),
        }
    }
}

/// A sentence in English with its Thai under it. Thai may be empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bilingual {
    pub en: String,
    pub th: String,
}

impl Bilingual {
    pub fn new(en: impl Into<String>, th: impl Into<String>) -> Self {
        Self {
            en: en.into(),
            th: th.into(),
        }
    }
}

/// One row of the ticket stub: a short label and its value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detail {
    /// Plain-text label, also the text body's `Label:` prefix.
    pub label: &'static str,
    /// One line per `\n`: a line break in the HTML, " / " in the text.
    pub value: String,
}

/// A link: the button (primary) or a quieter one under it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub label: String,
    pub url: String,
}

/// Everything a mail says, independent of how it is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Email {
    /// Inbox preview line (hidden in the body).
    pub preheader: String,
    pub tone: Tone,
    /// The coloured label, e.g. "Seat confirmed".
    pub label: Bilingual,
    pub title: Bilingual,
    /// "Hi {name}," — `None` when there is no name worth using.
    pub greeting_name: Option<String>,
    pub paragraphs: Vec<Bilingual>,
    /// Shown as "What to fix" style callout, if any.
    pub callout: Option<(&'static str, Bilingual)>,
    pub details: Vec<Detail>,
    pub primary: Option<Link>,
    pub secondary: Vec<Link>,
    pub footer: Bilingual,
}

/// Escape for HTML text and attribute values.
pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Strip line breaks from anything that lands in a header or a one-line field.
pub fn clean(s: &str) -> String {
    s.replace(['\r', '\n'], " ")
}

impl Email {
    /// The plain-text body: the same words and every link, in reading order.
    pub fn text(&self) -> String {
        let mut out = String::new();
        if let Some(name) = &self.greeting_name {
            out.push_str(&format!("Hi {},\n\n", clean(name)));
        }
        push_pair(&mut out, &self.title);
        out.push('\n');
        for p in &self.paragraphs {
            push_pair(&mut out, p);
            out.push('\n');
        }
        if let Some((heading, body)) = &self.callout {
            out.push_str(&format!("{heading}: {}\n", body.en));
            if !body.th.is_empty() {
                out.push_str(&format!("สิ่งที่ต้องแก้: {}\n", body.th));
            }
            out.push('\n');
        }
        for d in &self.details {
            let value: Vec<String> = d.value.lines().map(clean).collect();
            out.push_str(&format!("{}: {}\n", d.label, value.join(" / ")));
        }
        if !self.details.is_empty() {
            out.push('\n');
        }
        if let Some(link) = &self.primary {
            out.push_str(&format!("{}: {}\n", link.label, link.url));
        }
        for link in &self.secondary {
            out.push_str(&format!("{}: {}\n", link.label, link.url));
        }
        out.push('\n');
        push_pair(&mut out, &self.footer);
        out.trim_end().to_string()
    }

    /// The HTML body.
    pub fn html(&self) -> String {
        use palette::*;
        let (tone_fg, tone_bg) = self.tone.colours();
        let mut body = String::new();

        // Label chip, title, greeting.
        body.push_str(&format!(
            "<tr><td style=\"padding:32px 32px 0 32px;\"><span style=\"display:inline-block;padding:4px 10px;border-radius:999px;background:{tone_bg};color:{tone_fg};font-size:12px;font-weight:700;letter-spacing:0.02em;\">{}{}</span></td></tr>",
            escape(&self.label.en),
            thai_suffix(&self.label.th, " · ")
        ));
        body.push_str(&format!(
            "<tr><td style=\"padding:14px 32px 0 32px;\"><h1 style=\"margin:0;font-size:26px;line-height:1.25;font-weight:800;color:{INK};\">{}</h1>{}</td></tr>",
            escape(&self.title.en),
            match self.title.th.is_empty() {
                true => String::new(),
                false => format!(
                    "<p style=\"margin:6px 0 0 0;font-size:16px;line-height:1.5;font-weight:600;color:{MUTED};\">{}</p>",
                    escape(&self.title.th)
                ),
            }
        ));
        if let Some(name) = &self.greeting_name {
            body.push_str(&format!(
                "<tr><td style=\"padding:22px 32px 0 32px;font-size:16px;line-height:1.6;color:{INK};\">Hi {},</td></tr>",
                escape(&clean(name))
            ));
        }
        for p in &self.paragraphs {
            body.push_str(&format!(
                "<tr><td style=\"padding:12px 32px 0 32px;\"><p style=\"margin:0;font-size:16px;line-height:1.6;color:{INK};\">{}</p>{}</td></tr>",
                escape(&p.en),
                thai_line(&p.th)
            ));
        }
        if let Some((heading, text)) = &self.callout {
            body.push_str(&format!(
                "<tr><td style=\"padding:18px 32px 0 32px;\"><table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\" style=\"border-left:4px solid {ACCENT};background:{STUB};border-radius:6px;\"><tr><td style=\"padding:14px 16px;\"><p style=\"margin:0;font-size:15px;line-height:1.55;color:{INK};\"><strong>{}:</strong> {}</p>{}</td></tr></table></td></tr>",
                escape(heading),
                escape(&text.en),
                thai_line(&text.th)
            ));
        }
        if !self.details.is_empty() {
            let rows: String = self
                .details
                .iter()
                .map(|d| {
                    format!(
                        "<tr><td style=\"padding:6px 0;width:72px;vertical-align:top;font-size:12px;font-weight:700;letter-spacing:0.06em;text-transform:uppercase;color:{MUTED};\">{}</td><td style=\"padding:6px 0;font-size:15px;line-height:1.5;color:{INK};\">{}</td></tr>",
                        escape(d.label),
                        d.value
                            .lines()
                            .map(escape)
                            .collect::<Vec<_>>()
                            .join("<br>")
                    )
                })
                .collect();
            body.push_str(&format!(
                "<tr><td style=\"padding:22px 32px 0 32px;\"><table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\" style=\"background:{STUB};border:1px dashed {STUB_EDGE};border-radius:10px;\"><tr><td style=\"padding:14px 18px;\"><table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\">{rows}</table></td></tr></table></td></tr>"
            ));
        }
        if let Some(link) = &self.primary {
            body.push_str(&format!(
                "<tr><td style=\"padding:26px 32px 0 32px;\"><table role=\"presentation\" cellpadding=\"0\" cellspacing=\"0\"><tr><td style=\"border-radius:8px;background:{ACCENT};\"><a href=\"{}\" style=\"display:inline-block;padding:14px 24px;font-size:16px;font-weight:700;color:{INK};text-decoration:none;border-radius:8px;\">{}</a></td></tr></table></td></tr>",
                escape(&link.url),
                escape(&link.label)
            ));
        }
        if !self.secondary.is_empty() {
            let links: Vec<String> = self
                .secondary
                .iter()
                .map(|l| {
                    format!(
                        "<a href=\"{}\" style=\"color:{INK};font-weight:600;text-decoration:underline;\">{}</a>",
                        escape(&l.url),
                        escape(&l.label)
                    )
                })
                .collect();
            body.push_str(&format!(
                "<tr><td style=\"padding:16px 32px 0 32px;font-size:14px;line-height:1.6;color:{MUTED};\">{}</td></tr>",
                links.join(" &nbsp;·&nbsp; ")
            ));
        }
        body.push_str("<tr><td style=\"padding:0 0 32px 0;\"></td></tr>");

        format!(
            "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><meta name=\"color-scheme\" content=\"light\"><meta name=\"supported-color-schemes\" content=\"light\"><title>{title}</title></head>\
<body style=\"margin:0;padding:0;background:{PAGE};\">\
<div style=\"display:none;max-height:0;overflow:hidden;opacity:0;color:transparent;\">{preheader}</div>\
<table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\" style=\"background:{PAGE};font-family:{FONT};\"><tr><td align=\"center\" style=\"padding:24px 12px;\">\
<table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\" style=\"max-width:600px;\">\
<tr><td style=\"background:{NIGHT};border-radius:14px 14px 0 0;padding:18px 32px;\"><span style=\"font-size:20px;font-weight:800;letter-spacing:-0.01em;color:{NIGHT_TEXT};\">BeThere</span><span style=\"display:inline-block;width:8px;height:8px;margin-left:6px;border-radius:50%;background:{ACCENT};\"></span></td></tr>\
<tr><td style=\"background:{CARD};border-radius:0 0 14px 14px;\"><table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\">{body}</table></td></tr>\
<tr><td style=\"padding:18px 32px 0 32px;font-size:12px;line-height:1.6;color:{MUTED};text-align:center;\">{footer}</td></tr>\
</table></td></tr></table></body></html>",
            title = escape(&self.title.en),
            preheader = escape(&self.preheader),
            footer = format_args!(
                "{}{}",
                escape(&self.footer.en),
                thai_suffix(&self.footer.th, "<br>")
            ),
        )
    }
}

fn push_pair(out: &mut String, pair: &Bilingual) {
    out.push_str(&pair.en);
    out.push('\n');
    if !pair.th.is_empty() {
        out.push_str(&pair.th);
        out.push('\n');
    }
}

fn thai_line(th: &str) -> String {
    match th.is_empty() {
        true => String::new(),
        false => format!(
            "<p style=\"margin:4px 0 0 0;font-size:15px;line-height:1.6;color:{};\">{}</p>",
            palette::MUTED,
            escape(th)
        ),
    }
}

fn thai_suffix(th: &str, sep: &str) -> String {
    match th.is_empty() {
        true => String::new(),
        false => format!("{sep}{}", escape(th)),
    }
}
