//! Pont vers l'API Claude, côté serveur : un chuchotement qui n'est pas une commande part vers l'API dans une
//! tâche à part (l'appel HTTPS est bloquant), et la réponse revient au tour suivant du gestionnaire, qui la
//! chuchote au joueur. Le moteur (`archbot::claude`) fournit le prompt, la requête et la mémoire courte.
//!
//! Une conversation par (bot, joueur), oubliée après 15 minutes de silence. Un message reçu pendant qu'une
//! requête est en cours attend sa réponse, puis part avec les suivants. Au-delà de `ArchBot.Claude.MaxPerHour`
//! requêtes par heure, ou en cas d'échec, le bot répond comme avant (aide des commandes).

use super::chat::whisper;
use crate::world::WorldState;
use crate::{info, warn};
use archbot::claude::{self, ClaudeError, Conversation, Credential, HourlyLimit, Persona, Settings};
use archbot::commands::HELP;
use archbot::{BotConfig, Metrics};
use std::collections::HashMap;
use std::time::Instant;
use tokio::sync::mpsc;

/// Conversation d'un bot avec un joueur.
struct Talk {
    conv: Conversation,
    system: String,
    /// Session du joueur, pour lui chuchoter la réponse.
    player_sid: u32,
    pending: bool,
    waiting: Vec<String>,
}

/// Réponse d'une requête, rendue par la tâche qui l'a envoyée.
struct Reply {
    key: (u32, u32),
    bot_sid: u32,
    result: Result<String, ClaudeError>,
}

pub struct Bridge {
    settings: Settings,
    credential: Credential,
    limit: HourlyLimit,
    history: usize,
    debug: bool,
    /// Par (session du bot, personnage du joueur).
    talks: HashMap<(u32, u32), Talk>,
    tx: mpsc::UnboundedSender<Reply>,
    rx: mpsc::UnboundedReceiver<Reply>,
}

impl Bridge {
    /// Le pont, si `ArchBot.Claude.Enable` est actif et qu'un identifiant d'accès est trouvé.
    pub fn new(cfg: &BotConfig) -> Option<Bridge> {
        if !cfg.claude {
            return None;
        }
        let Some(credential) = claude::resolve_credential(&cfg.claude_api_key.0, |k| std::env::var(k).ok()) else {
            warn!("[archbot] ArchBot.Claude.Enable = 1, mais ni ArchBot.Claude.ApiKey, ni ANTHROPIC_API_KEY, ni ANTHROPIC_AUTH_TOKEN : pont Claude désactivé");
            return None;
        };
        let settings = Settings {
            model: cfg.claude_model.clone(),
            effort: cfg.claude_effort.clone(),
            max_tokens: cfg.claude_max_tokens,
            base_url: cfg.claude_base_url.clone(),
        };
        let effort = if settings.effort.is_empty() { "celui du modèle" } else { settings.effort.as_str() };
        let limit = if cfg.claude_max_per_hour == 0 { "sans limite".to_string() } else { format!("{} requêtes par heure au plus", cfg.claude_max_per_hour) };
        let at = if settings.base_url == claude::API_URL { String::new() } else { format!(", adresse {}", settings.base_url) };
        info!("[archbot] pont Claude actif : modèle {}, effort {effort}, {limit}{at}", settings.model);
        let (tx, rx) = mpsc::unbounded_channel();
        Some(Bridge {
            settings,
            credential,
            limit: HourlyLimit::new(cfg.claude_max_per_hour),
            history: cfg.claude_history,
            debug: cfg.debug,
            talks: HashMap::new(),
            tx,
            rx,
        })
    }

    /// Message `text` du joueur (session `player_sid`, personnage `player_cid`) au bot `bot_sid`. Faux si la limite
    /// horaire est atteinte : l'appelant répond alors autrement.
    pub fn ask(&mut self, bot_sid: u32, player_sid: u32, player_cid: u32, persona: &Persona, text: &str, metrics: &mut Metrics) -> bool {
        let now = Instant::now();
        let key = (bot_sid, player_cid);
        let talk = self.talks.entry(key).or_insert_with(|| Talk { conv: Conversation::new(now), system: String::new(), player_sid, pending: false, waiting: Vec::new() });
        talk.player_sid = player_sid;
        talk.system = claude::system_prompt(persona);
        if talk.pending {
            talk.waiting.push(text.to_string());
            return true;
        }
        if !self.limit.allow(now) {
            return false;
        }
        talk.conv.push_user(text, now);
        talk.conv.trim(self.history);
        talk.pending = true;
        spawn(&self.settings, &self.credential, &self.tx, key, bot_sid, claude::request_body(&self.settings, &talk.system, &talk.conv.turns()));
        metrics.chat_requests += 1;
        true
    }

    /// Réponses arrivées depuis le tour précédent : chuchotées aux joueurs ; messages en attente envoyés.
    pub fn drain(&mut self, st: &WorldState, chatter: bool, metrics: &mut Metrics) {
        let now = Instant::now();
        while let Ok(r) = self.rx.try_recv() {
            let Some(talk) = self.talks.get_mut(&r.key) else { continue };
            talk.pending = false;
            let bot = st.players.get(&r.bot_sid).map(|p| p.ch.name.clone()).unwrap_or_default();
            match r.result {
                Ok(text) => {
                    let line = claude::clip(&text, claude::REPLY_MAX_BYTES);
                    talk.conv.push_assistant(&line, now);
                    whisper(st, r.bot_sid, talk.player_sid, &line);
                    metrics.chat_replies += 1;
                    if self.debug {
                        info!("[archbot] {bot} répond par l'API Claude ({} octets)", line.len());
                    }
                }
                Err(e) => {
                    talk.conv.drop_unanswered();
                    metrics.chat_errors += 1;
                    warn!("[archbot] API Claude, réponse de {bot} : {e}");
                    if chatter {
                        whisper(st, r.bot_sid, talk.player_sid, HELP);
                    }
                }
            }
            if talk.waiting.is_empty() {
                continue;
            }
            let text = std::mem::take(&mut talk.waiting).join("\n");
            if !self.limit.allow(now) {
                continue;
            }
            talk.conv.push_user(&text, now);
            talk.conv.trim(self.history);
            talk.pending = true;
            spawn(&self.settings, &self.credential, &self.tx, r.key, r.bot_sid, claude::request_body(&self.settings, &talk.system, &talk.conv.turns()));
            metrics.chat_requests += 1;
        }
        self.talks.retain(|_, t| t.pending || t.conv.idle_since(now) < claude::CONVERSATION_IDLE);
    }
}

/// Envoie la requête dans une tâche bloquante ; la réponse revient par le canal.
fn spawn(settings: &Settings, credential: &Credential, tx: &mpsc::UnboundedSender<Reply>, key: (u32, u32), bot_sid: u32, body: serde_json::Value) {
    let (settings, credential, tx) = (settings.clone(), credential.clone(), tx.clone());
    tokio::task::spawn_blocking(move || {
        let result = claude::send(&settings, &credential, &body);
        let _ = tx.send(Reply { key, bot_sid, result });
    });
}

/// Ce que le bot `bot_sid` sait de lui-même, et le personnage du joueur `player_sid` qui lui parle.
pub fn persona(st: &WorldState, m: &super::manager::Manager, player_sid: u32, bot_sid: u32) -> Option<(u32, Persona)> {
    let (p, b, e) = (st.players.get(&player_sid)?, st.players.get(&bot_sid)?, m.bots.get(&bot_sid)?);
    Some((
        p.ch.id,
        Persona {
            name: b.ch.name.clone(),
            race: b.factors.ftype[0],
            class: b.factors.ftype[2],
            level: b.ch.level,
            activity: claude::activity(e.brain.state).into(),
            master: e.brain.companion().map(|c| c.master_name.clone()),
            player: p.ch.name.clone(),
        },
    ))
}
