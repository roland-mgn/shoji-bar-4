//! Sessions of AI assistants, told to the bar as their own hooks tell it. No AI is asked anything.

use crate::bar::{self, OURS};
use crate::engine::Ctx;
use serde_json::{Value, json};

/// A made-up session.
struct Session {
    provider: &'static str,
    id: String,
    project: &'static str,
}

const STEPS: [&str; 5] = [
    "Read how the forecast is loaded",
    "Keep the last answer for ten minutes",
    "Show the age of the forecast",
    "Write tests for no connection",
    "Run all tests",
];

impl Session {
    fn new(ctx: &Ctx, provider: &'static str, name: &str, project: &'static str) -> Self {
        // Not beginning with "tab-", which the bar keeps for the tabs it finds in Zen itself.
        let id = format!("{OURS}{}-{name}", ctx.id());
        let line = format!("ai remove {provider} {id}");
        ctx.at_end(move || {
            let _ = bar::send(&line);
        });
        Self { provider, id, project }
    }

    /// As Claude Code and Codex say it, through their hooks.
    fn hook(&self, event: &str, more: Value) -> Result<(), String> {
        let mut v = json!({
            "provider": self.provider,
            "session_id": self.id,
            "hook_event_name": event,
            "cwd": format!("/lab/{}", self.project),
            // The bar takes a session back whose process is gone.
            "pid": std::process::id(),
        });
        for (k, x) in more.as_object().into_iter().flatten() {
            v[k] = x.clone();
        }
        bar::send_json("ai-event", &v).map(drop)
    }

    /// As anything can say it.
    fn say(&self, state: &str, more: Value) -> Result<(), String> {
        let mut v = json!({
            "provider": self.provider,
            "task_id": self.id,
            "title": self.project,
            "state": state,
            "pid": std::process::id(),
        });
        for (k, x) in more.as_object().into_iter().flatten() {
            v[k] = x.clone();
        }
        bar::send_json("ai json", &v).map(drop)
    }

    fn todos(&self, at: usize) -> Result<(), String> {
        self.hook(
            "PreToolUse",
            json!({"tool_name": "TodoWrite", "tool_input": {"todos": steps(at)}}),
        )
    }
}

/// The steps with `at` of them done.
fn steps(at: usize) -> Vec<Value> {
    STEPS
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let status = match i.cmp(&at) {
                std::cmp::Ordering::Less => "completed",
                std::cmp::Ordering::Equal => "in_progress",
                std::cmp::Ordering::Greater => "pending",
            };
            json!({"content": s, "status": status})
        })
        .collect()
}

/// Long enough for "Done" to be seen before the session is taken back.
fn done_is_seen(ctx: &Ctx) {
    ctx.say("Done");
    ctx.secs(8.0);
}

/// Steps, a question, an approval and the end, as a whole session of Claude Code goes.
pub fn story(ctx: &Ctx) -> Result<(), String> {
    let s = Session::new(ctx, "claude-code", "story", "weather-app");
    s.hook("UserPromptSubmit", json!({"prompt": "Make the forecast work offline"}))?;
    if !ctx.secs(3.0) {
        return Ok(());
    }
    for at in 0..STEPS.len() {
        ctx.say(format!("Step {} of {}", at + 1, STEPS.len()));
        s.todos(at)?;
        if !ctx.secs(1.0) {
            return Ok(());
        }
        let (tool, input) = [
            ("Read", json!({"file_path": "/lab/weather-app/src/forecast.rs"})),
            ("Edit", json!({"file_path": "/lab/weather-app/src/cache.rs"})),
            ("Edit", json!({"file_path": "/lab/weather-app/src/view.rs"})),
            ("Write", json!({"file_path": "/lab/weather-app/tests/offline.rs"})),
            ("Bash", json!({"command": "cargo test", "description": "Run all tests"})),
        ][at]
            .clone();
        s.hook("PreToolUse", json!({"tool_name": tool, "tool_input": input}))?;
        if !ctx.secs(2.5) {
            return Ok(());
        }
        s.hook("PostToolUse", json!({"tool_name": tool}))?;
        if at == 1 {
            ctx.say("Asks a question");
            let ask = json!({"questions": [{"question": "Should an old forecast be greyed out or hidden?"}]});
            s.hook("PreToolUse", json!({"tool_name": "AskUserQuestion", "tool_input": ask}))?;
            if !ctx.secs(8.0) {
                return Ok(());
            }
            s.hook("PostToolUse", json!({"tool_name": "AskUserQuestion"}))?;
        }
        if at == 3 {
            ctx.say("Asks for permission");
            s.hook("Notification", json!({"notification_type": "permission_prompt",
                "message": "Claude needs your permission to use Bash"}))?;
            if !ctx.secs(6.0) {
                return Ok(());
            }
        }
    }
    s.todos(STEPS.len())?;
    s.hook("Stop", json!({}))?;
    done_is_seen(ctx);
    Ok(())
}

fn waits(ctx: &Ctx, event: &str, more: Value) -> Result<(), String> {
    let s = Session::new(ctx, "claude-code", "waits", "weather-app");
    s.hook("UserPromptSubmit", json!({"prompt": "Make the forecast work offline"}))?;
    ctx.secs(1.0);
    s.hook(event, more)?;
    ctx.say("Waits for an answer");
    ctx.secs(24.0);
    Ok(())
}

pub fn question(ctx: &Ctx) -> Result<(), String> {
    let ask = json!({"questions": [{"question": "Which cities should keep their forecast without a connection: only the ones marked as favorites, or every city that was opened in the last week?"}]});
    waits(ctx, "PreToolUse", json!({"tool_name": "AskUserQuestion", "tool_input": ask}))
}

pub fn approval(ctx: &Ctx) -> Result<(), String> {
    waits(ctx, "Notification", json!({"notification_type": "permission_prompt",
        "message": "Claude needs your permission to use Bash"}))
}

pub fn plan(ctx: &Ctx) -> Result<(), String> {
    waits(ctx, "PreToolUse", json!({"tool_name": "ExitPlanMode", "tool_input": {}}))
}

/// Three at once in one pill, of which one asks and one finishes.
pub fn three(ctx: &Ctx) -> Result<(), String> {
    let a = Session::new(ctx, "claude-code", "a", "weather-app");
    let b = Session::new(ctx, "claude-code", "b", "recipe-book");
    let c = Session::new(ctx, "claude-code", "c", "chess-clock");
    a.hook("UserPromptSubmit", json!({"prompt": "Make the forecast work offline"}))?;
    a.todos(1)?;
    ctx.secs(1.5);
    b.hook("UserPromptSubmit", json!({"prompt": "Sort recipes by season"}))?;
    ctx.secs(1.5);
    c.hook("UserPromptSubmit", json!({"prompt": "Add a pause between moves"}))?;
    ctx.say("All three work");
    if !ctx.secs(9.0) {
        return Ok(());
    }
    ctx.say("recipe-book asks something");
    let ask = json!({"questions": [{"question": "Is October autumn or winter for pumpkins?"}]});
    b.hook("PreToolUse", json!({"tool_name": "AskUserQuestion", "tool_input": ask}))?;
    if !ctx.secs(9.0) {
        return Ok(());
    }
    b.hook("PostToolUse", json!({"tool_name": "AskUserQuestion"}))?;
    ctx.say("chess-clock is done");
    c.hook("Stop", json!({}))?;
    a.todos(3)?;
    if !ctx.secs(9.0) {
        return Ok(());
    }
    a.hook("Stop", json!({}))?;
    b.hook("Stop", json!({}))?;
    done_is_seen(ctx);
    Ok(())
}

/// Codex, whose end comes as another message.
pub fn codex(ctx: &Ctx) -> Result<(), String> {
    let s = Session::new(ctx, "codex", "story", "chess-clock");
    s.hook("UserPromptSubmit", json!({"prompt": "Add a pause between moves"}))?;
    for command in ["rg pause src", "cargo check", "cargo test"] {
        ctx.say(command);
        s.hook("PreToolUse", json!({"tool_name": "shell", "tool_input": {"command": command}}))?;
        if !ctx.secs(4.0) {
            return Ok(());
        }
    }
    let end = json!({"provider": "codex", "type": "agent-turn-complete", "thread-id": s.id,
        "cwd": "/lab/chess-clock", "last-assistant-message": "The clock now pauses between moves."});
    bar::send_json("ai-event", &end)?;
    done_is_seen(ctx);
    Ok(())
}

/// The same short session for those that have no hooks here.
fn short(ctx: &Ctx, provider: &'static str, project: &'static str, with_steps: bool) -> Result<(), String> {
    let s = Session::new(ctx, provider, "short", project);
    let more = |focus: &str, at: usize| {
        if with_steps {
            json!({"focus": focus, "steps": steps(at)})
        } else {
            json!({"focus": focus})
        }
    };
    ctx.say("Works");
    s.say("working", more("Generating response…", 0))?;
    if !ctx.secs(4.0) {
        return Ok(());
    }
    s.say("working", more("Generating response…", 2))?;
    if !ctx.secs(4.0) {
        return Ok(());
    }
    ctx.say("Asks a question");
    let mut asks = more("Needs input", 2);
    asks["prompt"] = json!("Should I use Celsius or Fahrenheit?");
    s.say("question", asks)?;
    if !ctx.secs(8.0) {
        return Ok(());
    }
    s.say("working", more("Generating response…", 4))?;
    if !ctx.secs(4.0) {
        return Ok(());
    }
    s.say("done", more("Response ready", STEPS.len()))?;
    done_is_seen(ctx);
    Ok(())
}

pub fn desktop(ctx: &Ctx) -> Result<(), String> {
    short(ctx, "claude-desktop", "weather-app", true)
}
pub fn antigravity(ctx: &Ctx) -> Result<(), String> {
    short(ctx, "antigravity", "recipe-book", true)
}
pub fn chatgpt(ctx: &Ctx) -> Result<(), String> {
    short(ctx, "chatgpt-web", "Packing list for Norway", false)
}
pub fn gemini(ctx: &Ctx) -> Result<(), String> {
    short(ctx, "gemini-web", "Compare two train routes", false)
}
pub fn claude_web(ctx: &Ctx) -> Result<(), String> {
    short(ctx, "claude-web", "Letter to the landlord", false)
}
pub fn other(ctx: &Ctx) -> Result<(), String> {
    short(ctx, "lab-robot", "An assistant the bar doesn't know", true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_have_what_the_bar_reads() {
        let s = steps(2);
        assert_eq!(s.len(), STEPS.len());
        assert_eq!(s[1]["status"], "completed");
        assert_eq!(s[2]["status"], "in_progress");
        assert_eq!(s[3]["status"], "pending");
        assert!(s.iter().all(|s| s["content"].is_string()));
        assert!(steps(STEPS.len()).iter().all(|s| s["status"] == "completed"));
    }
}
