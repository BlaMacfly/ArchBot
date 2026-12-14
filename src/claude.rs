//! Pont vers l'API Claude : un bot répond en langage naturel quand un joueur lui chuchote autre chose qu'une
//! commande (`ArchBot.Claude.*`, désactivé par défaut).
//!
//! Tout ce qui se décide se fait ici, sans réseau, et se teste : le prompt système du personnage
//! ([`system_prompt`]), le corps de la requête Messages ([`request_body`]), la lecture de la réponse
//! ([`parse_response`]), la mise au format d'une ligne de discussion ([`clip`]), la mémoire courte d'une
//! conversation ([`Conversation`]) et la limite de requêtes par heure ([`HourlyLimit`]). Le transport
//! ([`send`], fonctionnalité `claude-http`) est un appel HTTPS bloquant : l'hôte le lance hors du tour du monde.
//!
//! Rust n'ayant pas de SDK Anthropic officiel, la requête suit la forme HTTP documentée de `POST /v1/messages`.

use serde_json::{json, Value};
use std::collections::VecDeque;
use std::fmt;
use std::time::{Duration, Instant};

/// Adresse de l'API (remplaçable par `ArchBot.Claude.BaseUrl`, pour un mandataire ou un essai local).
pub const API_URL: &str = "https://api.anthropic.com";
/// En-tête `anthropic-version`.
pub const API_VERSION: &str = "2026-10-21";
/// Bêta des modèles de repli côté serveur (`fallbacks: "default"`), quand le modèle les accepte.
pub const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
/// Modèle par défaut.
pub const DEFAULT_MODEL: &str = "claude-opus-5-5";
/// Taille d'une réponse chuchotée (le paquet de discussion d'ArchCore s'arrête à 512 octets).
pub const REPLY_MAX_BYTES: usize = 400;
/// Une conversation sans message depuis ce délai repart de zéro.
pub const CONVERSATION_IDLE: Duration = Duration::from_secs(15 * 60);
/// Efforts acceptés par `output_config.effort` (vide : celui du modèle).
pub const EFFORTS: &[&str] = &["", "low", "medium", "high", "xhigh", "max"];

/// Identifiant d'accès à l'API. Son `Debug` ne montre jamais la valeur.
#[derive(Clone, PartialEq, Eq)]
pub enum Credential {
    /// Clé d'API, envoyée dans `x-api-key`.
    ApiKey(String),
    /// Jeton OAuth, envoyé dans `Authorization: Bearer`.
    Bearer(String),
}

impl fmt::Debug for Credential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Credential::ApiKey(_) => f.write_str("ApiKey(***)"),
            Credential::Bearer(_) => f.write_str("Bearer(***)"),
        }
    }
}

/// L'identifiant à utiliser : `ArchBot.Claude.ApiKey` s'il est rempli, sinon la variable d'environnement
/// `ANTHROPIC_API_KEY`, sinon `ANTHROPIC_AUTH_TOKEN` (jeton). `env` lit une variable (injectée pour les tests).
pub fn resolve_credential(config_key: &str, env: impl Fn(&str) -> Option<String>) -> Option<Credential> {
    let config_key = config_key.trim();
    if !config_key.is_empty() {
        return Some(Credential::ApiKey(config_key.to_string()));
    }
    let var = |name: &str| env(name).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    var("ANTHROPIC_API_KEY").map(Credential::ApiKey).or_else(|| var("ANTHROPIC_AUTH_TOKEN").map(Credential::Bearer))
}

/// Réglages d'une requête.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub model: String,
    /// `output_config.effort` ; vide : non envoyé.
    pub effort: String,
    pub max_tokens: u32,
    pub base_url: String,
}

/// Le modèle accepte-t-il `fallbacks: "default"` (repli côté serveur après un refus) ?
pub fn supports_fallback(model: &str) -> bool {
    matches!(model, "claude-fable-5-2" | "claude-fable-5-1" | "claude-opus-5-5" | "claude-opus-5" | "claude-sonnet-5-5")
}

/// Ce que le bot sait de lui-même pour se présenter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Persona {
    pub name: String,
    /// Race ArchLord (1 humain, 2 orc, 3 elfe de lune, 4 dragon scion).
    pub race: i32,
    /// Classe ArchLord (1 corps à corps, 2 tir, 3 scion, 4 magie).
    pub class: i32,
    pub level: i32,
    /// Ce qu'il fait (voir [`activity`]).
    pub activity: String,
    /// Son maître, s'il est compagnon.
    pub master: Option<String>,
    /// Le joueur qui lui parle.
    pub player: String,
}

/// Nom de la race.
pub fn race_name(race: i32) -> &'static str {
    match race {
        1 => "humain",
        2 => "orc",
        3 => "elfe de lune",
        4 => "dragon scion",
        _ => "aventurier",
    }
}

/// Nom de la classe, selon la race.
pub fn class_name(race: i32, class: i32) -> &'static str {
    match (race, class) {
        (1, 1) => "chevalier",
        (1, 2) => "archer",
        (1, 4) => "mage",
        (2, 1) => "berserker",
        (2, 2) => "chasseur",
        (2, 4) => "sorcier",
        (3, 1) => "bretteur",
        (3, 2) => "rôdeur",
        (3, 4) => "élémentaliste",
        (4, _) => "scion",
        (_, 1) => "guerrier",
        (_, 2) => "tireur",
        (_, 4) => "mage",
        _ => "aventurier",
    }
}

/// Ce que fait un bot, en quelques mots.
pub fn activity(state: crate::BotState) -> &'static str {
    use crate::BotState::*;
    match state {
        Idle => "tu te reposes",
        Exploring => "tu explores les environs",
        Following => "tu suis ton compagnon de route",
        Combat => "tu es en plein combat",
        Fleeing => "tu fuis un combat qui tourne mal",
        Recovering => "tu reprends des forces",
        Looting => "tu ramasses du butin",
        Dead => "tu viens de mourir et tu attends de revenir à la vie",
        Resurrecting => "tu reviens à la vie",
    }
}

/// Prompt système : qui est le bot et comment il répond.
pub fn system_prompt(p: &Persona) -> String {
    let mut s = format!(
        "Tu es {name}, {class} {race} de niveau {level}, un aventurier du monde d'ArchLord (le continent de Chantra). \
         {player}, un autre joueur, te chuchote un message en jeu. En ce moment, {activity}.",
        name = p.name,
        class = class_name(p.race, p.class),
        race = race_name(p.race),
        level = p.level,
        player = p.player,
        activity = p.activity,
    );
    match &p.master {
        Some(m) if *m == p.player => s.push_str(&format!(" Tu es le compagnon de {m} et tu le suis.")),
        Some(m) => s.push_str(&format!(" Tu es le compagnon de {m}.")),
        None => {}
    }
    s.push_str(
        "\n\nRéponds comme un joueur dans la discussion du jeu : une ou deux phrases courtes (300 caractères au plus), \
         en texte simple, sans mise en forme ni émoticônes, dans la langue du message du joueur. Reste dans l'univers \
         d'ArchLord ; si tu ne sais pas quelque chose sur le jeu, dis-le simplement plutôt que de l'inventer. Si l'on te \
         demande sincèrement si tu es une IA ou un bot, ne le nie pas.\n\nCommandes que tu comprends quand le joueur te \
         les chuchote mot pour mot : hire (tu deviens son compagnon), dismiss (tu reprends ta route), follow, stay, \
         come, attack, passive, defensive, aggressive, stop, status. Si le joueur semble vouloir l'une d'elles, \
         indique-lui le mot à chuchoter.",
    );
    s
}

/// Un message d'une conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turn {
    /// Vrai pour le joueur, faux pour le bot.
    pub user: bool,
    pub text: String,
}

/// Mémoire courte d'une conversation entre un bot et un joueur.
#[derive(Clone, Debug)]
pub struct Conversation {
    turns: VecDeque<Turn>,
    last: Instant,
}

impl Conversation {
    pub fn new(now: Instant) -> Self {
        Conversation { turns: VecDeque::new(), last: now }
    }

    pub fn turns(&self) -> Vec<Turn> {
        self.turns.iter().cloned().collect()
    }

    pub fn idle_since(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.last)
    }

    /// Message du joueur ; une conversation restée muette depuis [`CONVERSATION_IDLE`] repart de zéro.
    pub fn push_user(&mut self, text: &str, now: Instant) {
        if self.idle_since(now) >= CONVERSATION_IDLE {
            self.turns.clear();
        }
        match self.turns.back_mut() {
            Some(t) if t.user => {
                t.text.push('\n');
                t.text.push_str(text);
            }
            _ => self.turns.push_back(Turn { user: true, text: text.to_string() }),
        }
        self.last = now;
    }

    /// Réponse du bot.
    pub fn push_assistant(&mut self, text: &str, now: Instant) {
        self.turns.push_back(Turn { user: false, text: text.to_string() });
        self.last = now;
    }

    /// Retire le dernier message du joueur resté sans réponse (après un échec).
    pub fn drop_unanswered(&mut self) {
        if self.turns.back().is_some_and(|t| t.user) {
            self.turns.pop_back();
        }
    }

    /// Ne garde que les `max` derniers messages, en commençant par un message du joueur (au moins le dernier).
    pub fn trim(&mut self, max: usize) {
        while self.turns.len() > max.max(1) {
            self.turns.pop_front();
        }
        while self.turns.len() > 1 && self.turns.front().is_some_and(|t| !t.user) {
            self.turns.pop_front();
        }
    }
}

/// Requêtes permises par heure glissante (0 : sans limite).
#[derive(Clone, Debug)]
pub struct HourlyLimit {
    max: u32,
    sent: VecDeque<Instant>,
}

impl HourlyLimit {
    pub fn new(max: u32) -> Self {
        HourlyLimit { max, sent: VecDeque::new() }
    }

    /// Vrai si une requête peut partir maintenant ; elle est alors comptée.
    pub fn allow(&mut self, now: Instant) -> bool {
        while self.sent.front().is_some_and(|t| now.saturating_duration_since(*t) >= Duration::from_secs(3600)) {
            self.sent.pop_front();
        }
        if self.max != 0 && self.sent.len() >= self.max as usize {
            return false;
        }
        self.sent.push_back(now);
        true
    }
}

/// Corps JSON de `POST /v1/messages`. La réflexion reste celle du modèle (adaptative) ; l'effort la règle.
pub fn request_body(s: &Settings, system: &str, turns: &[Turn]) -> Value {
    let messages: Vec<Value> =
        turns.iter().map(|t| json!({ "role": if t.user { "user" } else { "assistant" }, "content": t.text })).collect();
    let mut body = json!({
        "model": s.model,
        "max_tokens": s.max_tokens,
        "system": system,
        "messages": messages,
    });
    if !s.effort.is_empty() {
        body["output_config"] = json!({ "effort": s.effort });
    }
    if supports_fallback(&s.model) {
        body["fallbacks"] = json!("default");
    }
    body
}

/// Échec d'une requête.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClaudeError {
    /// Réponse HTTP d'erreur : statut et message de l'API.
    Http(u16, String),
    /// Pas de réponse (réseau, délai).
    Network(String),
    /// Le modèle a refusé de répondre (`stop_reason: "refusal"`).
    Refusal,
    /// Réponse sans texte.
    Empty,
    /// Réponse illisible.
    Parse(String),
    /// Transport absent (compilé sans `claude-http`).
    Unavailable,
}

impl fmt::Display for ClaudeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ClaudeError::Http(code, msg) => write!(f, "HTTP {code} : {msg}"),
            ClaudeError::Network(e) => write!(f, "réseau : {e}"),
            ClaudeError::Refusal => f.write_str("refus du modèle"),
            ClaudeError::Empty => f.write_str("réponse sans texte"),
            ClaudeError::Parse(e) => write!(f, "réponse illisible : {e}"),
            ClaudeError::Unavailable => f.write_str("transport HTTPS absent de cette compilation"),
        }
    }
}

/// Texte d'une réponse de l'API (blocs `text` mis bout à bout), après vérification de `stop_reason`.
pub fn parse_response(body: &str) -> Result<String, ClaudeError> {
    let v: Value = serde_json::from_str(body).map_err(|e| ClaudeError::Parse(e.to_string()))?;
    if v.get("stop_reason").and_then(Value::as_str) == Some("refusal") {
        return Err(ClaudeError::Refusal);
    }
    let Some(content) = v.get("content").and_then(Value::as_array) else {
        return Err(ClaudeError::Parse("champ content absent".into()));
    };
    let text: Vec<&str> =
        content.iter().filter(|b| b.get("type").and_then(Value::as_str) == Some("text")).filter_map(|b| b.get("text").and_then(Value::as_str)).collect();
    let text = text.join(" ");
    if text.trim().is_empty() {
        return Err(ClaudeError::Empty);
    }
    Ok(text)
}

/// Message d'une réponse d'erreur de l'API (`{"error": {"message": …}}`), ou le début du corps.
pub fn error_message(body: &str) -> String {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v.pointer("/error/message").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_else(|| body.chars().take(200).collect())
}

/// Une ligne de discussion : blancs et retours à la ligne réduits à une espace, guillemets d'encadrement ôtés,
/// coupée à `max_bytes` octets (UTF-8) sur une fin de phrase si possible, sinon sur un mot, avec « … ».
pub fn clip(text: &str, max_bytes: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let flat = flat.trim_matches(|c| matches!(c, '"' | '«' | '»' | '“' | '”')).trim().to_string();
    if flat.len() <= max_bytes {
        return flat;
    }
    let budget = max_bytes.saturating_sub('…'.len_utf8());
    let mut end = budget;
    while !flat.is_char_boundary(end) {
        end -= 1;
    }
    let head = &flat[..end];
    if let Some(i) = head.rfind(['.', '!', '?']).filter(|&i| i >= budget / 2) {
        return head[..=i].to_string();
    }
    let cut = head.rfind(' ').filter(|&i| i >= budget / 2).unwrap_or(head.len());
    format!("{}…", head[..cut].trim_end())
}

/// Délai avant une nouvelle tentative : statut 429, 500 et plus (529 compris) et erreurs réseau, deux fois au plus.
pub fn retry_delay(attempt: u32, status: Option<u16>, retry_after: Option<&str>) -> Option<Duration> {
    if attempt >= 2 {
        return None;
    }
    let retryable = match status {
        None => true,
        Some(code) => code == 429 || code >= 500,
    };
    if !retryable {
        return None;
    }
    let hinted = retry_after.and_then(|v| v.trim().parse::<f64>().ok()).filter(|s| s.is_finite() && *s >= 0.0);
    Some(Duration::from_secs_f64(hinted.unwrap_or((attempt + 1) as f64).min(10.0)))
}

/// Envoie la requête et rend le texte de la réponse. Bloquant (60 s au plus par tentative) : à lancer hors du
/// tour du monde.
#[cfg(feature = "claude-http")]
pub fn send(s: &Settings, credential: &Credential, body: &Value) -> Result<String, ClaudeError> {
    let url = format!("{}/v1/messages", s.base_url.trim_end_matches('/'));
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(60)).build();
    let payload = body.to_string();
    let mut attempt = 0;
    loop {
        let mut req = agent.post(&url).set("content-type", "application/json").set("anthropic-version", API_VERSION);
        req = match credential {
            Credential::ApiKey(k) => req.set("x-api-key", k),
            Credential::Bearer(t) => req.set("authorization", &format!("Bearer {t}")),
        };
        if body.get("fallbacks").is_some() {
            req = req.set("anthropic-beta", FALLBACK_BETA);
        }
        let (err, status, retry_after) = match req.send_string(&payload) {
            Ok(resp) => return resp.into_string().map_err(|e| ClaudeError::Network(e.to_string())).and_then(|t| parse_response(&t)),
            Err(ureq::Error::Status(code, resp)) => {
                let after = resp.header("retry-after").map(str::to_string);
                (ClaudeError::Http(code, error_message(&resp.into_string().unwrap_or_default())), Some(code), after)
            }
            Err(e) => (ClaudeError::Network(e.to_string()), None, None),
        };
        match retry_delay(attempt, status, retry_after.as_deref()) {
            Some(d) => std::thread::sleep(d),
            None => return Err(err),
        }
        attempt += 1;
    }
}

/// Sans transport HTTPS : toute requête échoue.
#[cfg(not(feature = "claude-http"))]
pub fn send(_s: &Settings, _credential: &Credential, _body: &Value) -> Result<String, ClaudeError> {
    Err(ClaudeError::Unavailable)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn persona() -> Persona {
        Persona {
            name: "Ozir".into(),
            race: 1,
            class: 4,
            level: 12,
            activity: activity(crate::BotState::Exploring).into(),
            master: Some("Marty".into()),
            player: "Marty".into(),
        }
    }

    #[test]
    fn identifiant_de_la_configuration_puis_de_l_environnement() {
        let env = |k: &str| match k {
            "ANTHROPIC_API_KEY" => Some("cle-env".to_string()),
            "ANTHROPIC_AUTH_TOKEN" => Some("jeton".to_string()),
            _ => None,
        };
        assert_eq!(resolve_credential(" cle-conf ", env), Some(Credential::ApiKey("cle-conf".into())));
        assert_eq!(resolve_credential("", env), Some(Credential::ApiKey("cle-env".into())));
        let token_only = |k: &str| (k == "ANTHROPIC_AUTH_TOKEN").then(|| "jeton".to_string());
        assert_eq!(resolve_credential("", token_only), Some(Credential::Bearer("jeton".into())));
        assert_eq!(resolve_credential("", |_| Some("  ".into())), None);
        assert_eq!(format!("{:?}", Credential::ApiKey("secret".into())), "ApiKey(***)");
    }

    #[test]
    fn prompt_du_personnage() {
        let s = system_prompt(&persona());
        assert!(s.starts_with("Tu es Ozir, mage humain de niveau 12"));
        assert!(s.contains("Marty, un autre joueur"));
        assert!(s.contains("tu explores les environs"));
        assert!(s.contains("Tu es le compagnon de Marty et tu le suis."));
        assert!(s.contains("ne le nie pas"));
        assert!(s.contains("hire"));
        let free = Persona { master: None, ..persona() };
        assert!(!system_prompt(&free).contains("compagnon de Marty"));
        assert_eq!(class_name(2, 2), "chasseur");
        assert_eq!(class_name(4, 3), "scion");
    }

    #[test]
    fn corps_de_requete() {
        let s = Settings { model: DEFAULT_MODEL.into(), effort: "low".into(), max_tokens: 2048, base_url: API_URL.into() };
        let turns = [Turn { user: true, text: "salut".into() }, Turn { user: false, text: "bonjour".into() }, Turn { user: true, text: "ça va ?".into() }];
        let b = request_body(&s, "système", &turns);
        assert_eq!(b["model"], "claude-opus-5-5");
        assert_eq!(b["max_tokens"], 2048);
        assert_eq!(b["system"], "système");
        assert_eq!(b["output_config"]["effort"], "low");
        assert_eq!(b["fallbacks"], "default");
        assert_eq!(b["messages"][1]["role"], "assistant");
        assert_eq!(b["messages"][2]["content"], "ça va ?");
        assert!(b.get("thinking").is_none() && b.get("temperature").is_none());
        let haiku = Settings { model: "claude-haiku-5-5".into(), effort: String::new(), ..s };
        let b = request_body(&haiku, "x", &turns[..1]);
        assert!(b.get("fallbacks").is_none() && b.get("output_config").is_none());
    }

    #[test]
    fn lecture_de_la_reponse() {
        let ok = r#"{"content":[{"type":"thinking","thinking":""},{"type":"text","text":"Je chasse des loups."},{"type":"text","text":"Tu viens ?"}],"stop_reason":"end_turn"}"#;
        assert_eq!(parse_response(ok), Ok("Je chasse des loups. Tu viens ?".into()));
        assert_eq!(parse_response(r#"{"content":[],"stop_reason":"refusal"}"#), Err(ClaudeError::Refusal));
        assert_eq!(parse_response(r#"{"content":[{"type":"thinking","thinking":""}],"stop_reason":"max_tokens"}"#), Err(ClaudeError::Empty));
        assert!(matches!(parse_response("pas du json"), Err(ClaudeError::Parse(_))));
        assert_eq!(error_message(r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#), "invalid x-api-key");
    }

    #[test]
    fn une_ligne_de_discussion() {
        assert_eq!(clip("  « Salut !\n\nJe chasse.  »  ", 100), "Salut ! Je chasse.");
        let long = "Une phrase assez longue pour remplir. ".repeat(20);
        let c = clip(&long, 120);
        assert!(c.len() <= 120 && c.ends_with('.'), "{c}");
        let words = "mot ".repeat(100);
        let c = clip(&words, 50);
        assert!(c.len() <= 50 && c.ends_with('…') && !c.contains("mo…"), "{c}");
        let accents = "é".repeat(300);
        assert!(clip(&accents, 101).len() <= 101);
    }

    #[test]
    fn conversation_courte_et_alternee() {
        let t0 = Instant::now();
        let mut c = Conversation::new(t0);
        c.push_user("a", t0);
        c.push_user("b", t0);
        assert_eq!(c.turns(), vec![Turn { user: true, text: "a\nb".into() }]);
        c.push_assistant("r1", t0);
        c.push_user("c", t0);
        c.push_assistant("r2", t0);
        c.push_user("d", t0);
        c.trim(2);
        assert_eq!(c.turns().len(), 1);
        assert!(c.turns()[0].user && c.turns()[0].text == "d");
        c.drop_unanswered();
        assert!(c.turns().is_empty());
        c.push_user("e", t0);
        c.push_user("f", t0 + CONVERSATION_IDLE);
        assert_eq!(c.turns(), vec![Turn { user: true, text: "f".into() }]);
    }

    #[test]
    fn limite_horaire() {
        let t0 = Instant::now();
        let mut l = HourlyLimit::new(2);
        assert!(l.allow(t0) && l.allow(t0));
        assert!(!l.allow(t0 + Duration::from_secs(10)));
        assert!(l.allow(t0 + Duration::from_secs(3600)));
        let mut free = HourlyLimit::new(0);
        assert!((0..1000).all(|_| free.allow(t0)));
    }

    #[test]
    fn nouvelles_tentatives() {
        assert_eq!(retry_delay(0, Some(429), Some("3")), Some(Duration::from_secs(3)));
        assert_eq!(retry_delay(1, Some(529), None), Some(Duration::from_secs(2)));
        assert_eq!(retry_delay(0, None, None), Some(Duration::from_secs(1)));
        assert_eq!(retry_delay(2, Some(500), None), None);
        assert_eq!(retry_delay(0, Some(401), None), None);
        assert_eq!(retry_delay(0, Some(400), None), None);
        assert_eq!(retry_delay(0, Some(429), Some("600")), Some(Duration::from_secs(10)));
    }
}
