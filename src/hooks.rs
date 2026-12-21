use crate::model::Startup;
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
    fn evaluate_json(&mut self, name: &str, script: &str) -> Result<String> {
        let output = self
            .0
            .eval(Source::from_bytes(script))
            .map_err(|e| anyhow!("{name}: {e}"))?
            .as_string()
            .with_context(|| format!("expected JSON from {name}"))?
            .to_std_string_escaped();
        ensure!(output.len() <= 8 * 1024 * 1024, "hook output too large");
        Ok(output)
    }

    /// Evaluate a proposed sign-in action at install time. It cannot emit file
    /// requests or leave events for a later hook (including on error).
    pub fn startup(&mut self, ctx: &Value) -> Result<Option<Startup>> {
        let arg = serde_json::to_string(&ctx.to_string())?;
        let script = format!(
            r#"(() => {{
                if (typeof startup !== "function") return "null";
                const previous = __events;
                __events = [];
                try {{
                    const result = startup(JSON.parse({arg}));
                    if (result && typeof result.then === "function")
                        throw new Error("use synchronous hooks");
                    const output = JSON.stringify(result ?? null);
                    // Check the serialized shape too, since objects can define toJSON.
                    if (result != null && output?.[0] !== "{{")
                        throw new Error("expected a startup object or null");
                    if (__events.length) throw new Error("startup cannot emit events");
                    return output;
                }} finally {{
                    __events = previous;
                }}
            }})()"#
        );
        let output = self.evaluate_json("startup", &script)?;
        let proposal: Option<Startup> =
            serde_json::from_str(&output).context("invalid startup result")?;
        if let Some(startup) = &proposal {
            startup.validate().context("invalid startup result")?;
        }
        Ok(proposal)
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
        let events = self.evaluate_json(name, &script)?;
        Ok(serde_json::from_str(&events)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn startup_is_optional_and_keeps_literal_arguments() -> Result<()> {
        for script in [
            "",
            "function startup() {}",
            "function startup() { return null; }",
        ] {
            assert!(Hooks::new(script)?.startup(&Value::Null)?.is_none());
        }
        let mut hooks = Hooks::new(
            r#"function startup(ctx) {
                if (!ctx.executable) return null;
                const launch = {executable:ctx.executable};
                if (ctx.background) launch.args = ["--background", ctx.profile];
                return launch;
            }"#,
        )?;
        assert!(hooks.startup(&json!({}))?.is_none());
        let mut ctx = json!({"executable":"bin/앱.exe","profile":"한글 🚀 \"작업 폴더\""});
        let plain = hooks.startup(&ctx)?.unwrap();
        assert_eq!(plain.executable, "bin/앱.exe");
        assert!(plain.args.is_empty());
        ctx["background"] = json!(true);
        let background = hooks.startup(&ctx)?.unwrap();
        assert_eq!(background.args, ["--background", "한글 🚀 \"작업 폴더\""]);
        Ok(())
    }

    #[test]
    fn startup_rejects_invalid_results_and_never_forwards_events() -> Result<()> {
        for body in [
            "return false",
            "return 'app.exe'",
            "return ['app.exe', []]",
            "return { toJSON() { return ['app.exe', []]; } }",
            "return {}",
            "return {executable:'../app.exe'}",
            "return {executable:'app.cmd'}",
            "return {executable:'app.exe', args:'--background'}",
            "return {executable:'app.exe', args:['bad\\0arg']}",
            "return {executable:'app.exe', checked:true}",
            "return {executable:'app.exe', command:'extra'}",
            "return Promise.resolve(null)",
            "writeFile('ignored', 'text'); return null",
            "return { get executable() { log('ignored'); return 'app.exe'; } }",
            "writeFile('ignored', 'text'); fail('stop')",
        ] {
            let mut hooks = Hooks::new(&format!("function startup() {{ {body} }}"))?;
            assert!(hooks.startup(&Value::Null).is_err(), "{body}");
            assert!(hooks.call(Hook::AfterInstall, &Value::Null)?.is_empty());
        }
        Ok(())
    }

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
