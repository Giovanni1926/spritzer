//! Guide del sito (GitHub Pages) collegate alle impostazioni: quale guida spetta a una categoria
//! e l'URL della pagina nella lingua dell'interfaccia. Logica pura, senza apertura del browser.

use crate::entity::i18n::Lang;

/// Indirizzo base del sito pubblico di Spritzer (senza `/` finale).
pub const SITE_BASE_URL: &str = "https://giovanni1926.github.io/spritzer";

/// Slug delle guide (file `site/<lingua>/guide/<slug>.html`).
pub const GUIDE_SLUGS: [&str; 18] = [
    "getting-started",
    "shortcuts",
    "database",
    "env-variables",
    "ssh",
    "sandbox",
    "agents-integration",
    "installation",
    "terminals",
    "workspace",
    "agents",
    "usage",
    "explorer",
    "editor",
    "search",
    "api",
    "browser",
    "appearance",
];

/// Guida di una voce delle impostazioni.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Topic {
    Integrations,
    Sql,
    Ssh,
    Sandbox,
    EnvVariables,
    Appearance,
    Editor,
    Usage,
    Terminals,
    Browser,
    Installation,
}

impl Topic {
    /// Slug della guida su cui si apre questa voce.
    pub fn slug(self) -> &'static str {
        match self {
            Topic::Integrations => "agents-integration",
            Topic::Sql => "database",
            Topic::Ssh => "ssh",
            Topic::Sandbox => "sandbox",
            Topic::EnvVariables => "env-variables",
            Topic::Appearance => "appearance",
            Topic::Editor => "editor",
            Topic::Usage => "usage",
            Topic::Terminals => "terminals",
            Topic::Browser => "browser",
            Topic::Installation => "installation",
        }
    }
}

/// Id del pulsante «?» (guida) nei moduli delle impostazioni: uguale per tutte le schede.
pub const HELP_BUTTON_ID: u32 = 9000;

/// Guida delle categorie delle impostazioni generali, per nome italiano; `None` = nessuna guida
/// (e quindi nessuna icona «?»).
pub fn topic_of_category(name: &str) -> Option<Topic> {
    match name {
        "Integrazioni" => Some(Topic::Integrations),
        _ => None,
    }
}

/// URL della guida `slug` nella lingua `lang`.
pub fn guide_url(lang: Lang, slug: &str) -> String {
    format!("{SITE_BASE_URL}/{}/guide/{slug}.html", lang.id())
}

/// URL della guida di `topic` nella lingua `lang`.
pub fn topic_url(lang: Lang, topic: Topic) -> String {
    guide_url(lang, topic.slug())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    const TOPICS: [Topic; 11] = [
        Topic::Integrations,
        Topic::Sql,
        Topic::Ssh,
        Topic::Sandbox,
        Topic::EnvVariables,
        Topic::Appearance,
        Topic::Editor,
        Topic::Usage,
        Topic::Terminals,
        Topic::Browser,
        Topic::Installation,
    ];

    #[test]
    fn url_follows_language_and_topic() {
        assert_eq!(topic_url(Lang::It, Topic::Sql), "https://giovanni1926.github.io/spritzer/it/guide/database.html");
        assert_eq!(topic_url(Lang::En, Topic::Ssh), "https://giovanni1926.github.io/spritzer/en/guide/ssh.html");
        assert_eq!(topic_url(Lang::En, Topic::EnvVariables), "https://giovanni1926.github.io/spritzer/en/guide/env-variables.html");
        assert_eq!(topic_url(Lang::It, Topic::Integrations), "https://giovanni1926.github.io/spritzer/it/guide/agents-integration.html");
        assert_eq!(topic_url(Lang::It, Topic::Sandbox), "https://giovanni1926.github.io/spritzer/it/guide/sandbox.html");
    }

    #[test]
    fn categories_map_to_their_guide() {
        assert_eq!(topic_of_category("Integrazioni"), Some(Topic::Integrations));
        for name in ["Aspetto", "Dimensioni del testo", "Editor", "Suoni", "Agenti e consumo", "Terminali e finestre", "Link e browser", "Sistema", ""] {
            assert_eq!(topic_of_category(name), None, "{name}");
        }
    }

    #[test]
    fn every_used_slug_is_a_known_guide() {
        for t in TOPICS {
            assert!(GUIDE_SLUGS.contains(&t.slug()), "{:?}", t);
        }
    }

    #[test]
    fn every_used_slug_exists_in_the_site_for_both_languages() {
        let site = Path::new(env!("CARGO_MANIFEST_DIR")).join("site");
        for lang in [Lang::It, Lang::En] {
            for slug in GUIDE_SLUGS.iter().copied().chain(TOPICS.iter().map(|t| t.slug())) {
                let f = site.join(lang.id()).join("guide").join(format!("{slug}.html"));
                assert!(f.is_file(), "manca {}", f.display());
            }
        }
    }
}
