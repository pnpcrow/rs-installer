use anyhow::{Context as _, Result, anyhow, ensure};
use boa_engine::{Context, Script, Source};
use serde::Deserialize;
use serde_json::Value;

pub fn validate(text: &str) -> Result<()> {
    ensure!(text.len() <= 4 * 1024 * 1024, "script too large");
    Script::parse(Source::from_bytes(text), None, &mut Context::default())
        .map_err(|e| anyhow!("JavaScript: {e}"))?;
    Ok(())
}

const API: &str = r#"
"use strict";
let __events = [];
function log(message) { __events.push(["log", String(message), ""]); }
function fail(message) { throw new Error(String(message)); }
function writeFile(path, text) { __events.push(["write", String(path), String(text)]); }
function writeIni(path, sections) {
    const lines = [];
    for (const [section, values] of Object.entries(sections)) {
        if (!section || /[\r\n\[\]\0]/.test(section)) fail("Invalid INI section");
        lines.push("[" + section + "]");
        for (const [key, value] of Object.entries(values)) {
            if (!key || /[\r\n=\0]/.test(key) || /[\r\n\0]/.test(value)) fail("Invalid INI field");
            lines.push(key + "=" + value);
        }
        lines.push("");
    }
    writeFile(path, lines.join("\r\n"));
}
"#;

#[derive(Clone, Copy)]
pub enum Hook {
    BeforeInstall,
    AfterModule,
    AfterInstall,
    MigrateSettings,
    BeforeUninstall,
}
#[derive(Deserialize)]
pub struct Event(pub String, pub String, pub String);

/// One realm per installation. JS can only return requests, never open host files itself.
pub struct Hooks(Context);
impl Hooks {
    pub fn has_migration(&mut self) -> Result<bool> {
        Ok(self
            .0
            .eval(Source::from_bytes("typeof migrateSettings === 'function'"))
            .map_err(|e| anyhow!("migrateSettings: {e}"))?
            .to_boolean())
    }
    pub fn new(text: &str) -> Result<Self> {
        let mut ctx = Context::default();
        let limits = ctx.runtime_limits_mut();
        limits.set_loop_iteration_limit(250_000);
        limits.set_recursion_limit(96);
        limits.set_stack_size_limit(4096);
        ctx.eval(Source::from_bytes(API))
            .map_err(|e| anyhow!("{e}"))?;
        ctx.eval(Source::from_bytes(text))
            .map_err(|e| anyhow!("JavaScript: {e}"))?;
        Ok(Self(ctx))
    }
    pub fn call(&mut self, hook: Hook, ctx: &Value) -> Result<Vec<Event>> {
        let name = match hook {
            Hook::BeforeInstall => "beforeInstall",
            Hook::AfterModule => "afterModule",
            Hook::AfterInstall => "afterInstall",
            Hook::MigrateSettings => "migrateSettings",
            Hook::BeforeUninstall => "beforeUninstall",
        };
        let arg = serde_json::to_string(&ctx.to_string())?;
        let script = format!(
            r#"(() => {{
            if (typeof {name} === "function") {{
                const result = {name}(JSON.parse({arg}));
                if (result === false) fail("cancelled by {name}");
                if (result && typeof result.then === "function") fail("use synchronous hooks");
            }}
            const events = JSON.stringify(__events);
            __events = [];
            return events;
        }})()"#
        );
        let events = self
            .0
            .eval(Source::from_bytes(&script))
            .map_err(|e| anyhow!("{name}: {e}"))?
            .as_string()
            .context("expected JS events")?
            .to_std_string_escaped();
        ensure!(events.len() <= 8 * 1024 * 1024, "hook output too large");
        Ok(serde_json::from_str(&events)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn state_and_error() {
        let mut h=Hooks::new("let n=0; function afterModule(ctx){writeFile('ok',ctx.x + (++n))} function afterInstall(){fail('stop')}").unwrap();
        for i in 1..3 {
            let events = h
                .call(Hook::AfterModule, &serde_json::json!({"x":"한글"}))
                .unwrap();
            assert_eq!(events[0].2, format!("한글{i}"));
        }
        assert!(h.call(Hook::AfterInstall, &Value::Null).is_err());
        assert!(validate("throw Error('not evaluated');").is_ok());
        assert!(validate("function (").is_err());
    }
}
