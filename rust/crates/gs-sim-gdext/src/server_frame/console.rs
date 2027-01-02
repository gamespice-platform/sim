//! Statement boundaries and quoted arguments are shared by the queued, stdin and remote consoles.
use super::{Obj, admission::log, nodes::GSSimServerFrameNode, whole};
use crate::any_dict::Opt;
use crate::{
    game_frame::obj,
    gs_net::moderation::{fail, success},
    stock::Stock,
};
use godot::classes::{FileAccess, Os, Script, file_access::ModeFlags};
use godot::prelude::*;
static EXEC: Stock = Stock::new(
    "gs_console_exec.gd",
    &[
        "tokenize",
        "_execute_one",
        "split_statements",
        "execute",
        "_build_context",
        "_with_body",
    ],
);
static REGISTRY: Stock = Stock::new("gs_console_registry.gd", &["find_command", "find_cvar"]);
static STDIN: Stock = Stock::new("gs_stdin_console.gd", &["_read_tap", "_collect"]);
thread_local! {
    static CONTEXT:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_server/console/gs_cmd_context.gd").ok();
}
fn split(line: &GString, statements: bool) -> PackedStringArray {
    let mut out = PackedStringArray::new();
    let mut text = String::new();
    let mut quoted = false;
    let mut present = false;
    for ch in line.to_string().chars() {
        if ch == '"' {
            quoted = !quoted;
            present = true;
            if statements {
                text.push(ch);
            }
        } else if !quoted
            && if statements {
                ch == ';'
            } else {
                ch == ' ' || ch == '\t'
            }
        {
            if statements || present {
                out.push(&text);
                text.clear();
                present = false;
            }
        } else {
            present = true;
            text.push(ch);
        }
    }
    if if statements {
        !text.trim().is_empty()
    } else {
        present
    } {
        out.push(&text);
    }
    out
}
pub(super) fn tokens(console: &Obj, line: &GString) -> PackedStringArray {
    if EXEC.own(console) & 1 != 0 {
        return console.clone().call("tokenize", vslice![*line]).to();
    }
    split(line, false)
}
fn parts(console: &Obj, line: &GString) -> PackedStringArray {
    if EXEC.own(console) & 4 != 0 {
        return console
            .clone()
            .call("split_statements", vslice![*line])
            .to();
    }
    split(line, true)
}
pub(super) fn context(
    console: &mut Obj,
    name: &GString,
    args: &PackedStringArray,
    template: Option<&Obj>,
) -> Option<Obj> {
    let hooks = EXEC.own(console);
    if hooks & 16 != 0 {
        return console
            .call("_build_context", vslice![*name, *args, template.cloned()])
            .try_to()
            .ok();
    }
    let mut script = CONTEXT.with(|s| s.clone())?;
    let mut ctx = if let Some(template) = template {
        let mut ctx = script.call("new", &[]).try_to::<Obj>().ok()?;
        for key in [
            "source",
            "identity",
            "session",
            "permissions",
            "immunity",
            "reply_sink",
            "address",
            "pending",
        ] {
            ctx.set(key, &template.get(key));
        }
        ctx.set("command", &name.to_variant());
        ctx.set("args", &args.to_variant());
        ctx
    } else {
        script
            .call("console", vslice![*name, *args])
            .try_to::<Obj>()
            .ok()?
    };
    if hooks & 32 != 0 {
        return console.call("_with_body", vslice![ctx]).try_to().ok();
    }
    if ctx.get("session").is_nil() && whole(&ctx, "source") == 0 {
        let body = console.get("body_fn").to::<Callable>();
        if body.is_valid() {
            ctx.set("session", &body.call(&[]));
        }
    }
    Some(ctx)
}
fn lookup(console: &mut Obj, name: &GString, command: bool) -> Option<Obj> {
    let (flag, method, table) = if command {
        (1, "find_command", "_commands")
    } else {
        (2, "find_cvar", "_cvars")
    };
    if REGISTRY.own(console) & flag != 0 {
        return console.call(method, vslice![*name]).try_to().ok();
    }
    console
        .get(table)
        .to::<VarDictionary>()
        .get(name)?
        .try_to()
        .ok()
}
pub(super) fn execute(console: &mut Obj, line: &GString, template: Option<&Obj>) -> Option<Obj> {
    if EXEC.own(console) & 8 != 0 {
        return console
            .call("execute", vslice![*line, template.cloned()])
            .try_to()
            .ok();
    }
    let mut result = success(Variant::nil());
    for part in parts(console, line).as_slice() {
        result = statement(console, part, template);
    }
    result
}
pub(super) fn statement(console: &mut Obj, line: &GString, template: Option<&Obj>) -> Option<Obj> {
    if EXEC.own(console) & 2 != 0 {
        return console
            .call("_execute_one", vslice![*line, template.cloned()])
            .try_to()
            .ok();
    }
    let text = line.strip_edges();
    if text.is_empty() || text.to_string().starts_with("//") || text.to_string().starts_with('#') {
        return success(Variant::nil());
    }
    let words = tokens(console, &text);
    let Some(raw) = words.get(0) else {
        return success(Variant::nil());
    };
    let name = raw.to_lower();
    let args = PackedStringArray::from(&words.as_slice()[1..]);
    let aliases = console.get("_aliases").to::<VarDictionary>();
    let mut active = console.get("_expanding").to::<VarDictionary>();
    if let Some(expansion) = aliases.get(&name).filter(|_| !active.contains_key(&name)) {
        let mut expansion = expansion.stringify().to_string();
        for arg in args.as_slice() {
            expansion.push(' ');
            expansion.push_str(&arg.to_string());
        }
        active.set(&name, true);
        let result = execute(console, &GString::from(&expansion), template);
        active.remove(&name);
        return result;
    }
    let mut ctx = context(console, &name, &args, template)?;
    if let Some(command) = lookup(console, &name, true) {
        return console
            .call("_run_command", vslice![command, ctx])
            .try_to()
            .ok();
    }
    if let Some(cvar) = lookup(console, &name, false) {
        return console.call("_run_cvar", vslice![cvar, ctx]).try_to().ok();
    }
    let message = format!("Unknown command '{raw}'.");
    ctx.call("reply", vslice![message]);
    let suggestions = console
        .call("suggest", vslice![name, 3i64])
        .to::<PackedStringArray>();
    if !suggestions.is_empty() {
        let near = suggestions
            .as_slice()
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        ctx.call("reply", vslice![format!("Did you mean: {near}")]);
    }
    console.emit_signal("command_refused", vslice![ctx, "unknown command"]);
    fail("invalid", &message, "")
}
fn eof(stdin: &mut Obj) {
    if let Ok(mut node) = stdin.clone().try_cast::<godot::classes::Node>() {
        node.set_process(false);
    }
    log(
        "info",
        "console.stdin",
        "end of input; console input is off",
        VarDictionary::new(),
    );
}
pub(super) fn collect(stdin: &mut Obj) {
    if STDIN.own(stdin) & 2 != 0 {
        stdin.call("_collect", &[]);
        return;
    }
    let Some(mut reader) = obj(stdin, "_thread") else {
        return;
    };
    let chunk = reader.call("wait_to_finish", &[]).stringify();
    stdin.set("_thread", &Variant::nil());
    if chunk.is_empty() {
        let reads = whole(stdin, "_empty_reads") + 1;
        stdin.set("_empty_reads", &reads.to_variant());
        if reads >= 64 {
            eof(stdin);
            return;
        }
    } else {
        stdin.set("_empty_reads", &0i64.to_variant());
        for line in chunk.to_string().split('\n').filter(|s| !s.is_empty()) {
            stdin.call("_run", vslice![line]);
        }
    }
    if stdin.get("_stop").booleanize()
        || obj(stdin, "server").is_some_and(|server| whole(&server, "state") == 5)
    {
        if let Ok(mut node) = stdin.clone().try_cast::<godot::classes::Node>() {
            node.set_process(false);
        }
        return;
    }
    stdin.call("_start_read", &[]);
}
pub(super) fn tap(stdin: &mut Obj) {
    if STDIN.own(stdin) & 1 != 0 {
        stdin.call("_read_tap", &[]);
        return;
    }
    let alive = Os::singleton().is_process_running(whole(stdin, "_tap_pid") as i32);
    let offset = whole(stdin, "_tap_offset") as u64;
    let mut text = GString::new();
    if let Some(mut file) = FileAccess::open(&stdin.get("_tap_path").stringify(), ModeFlags::READ) {
        let size = file.get_length();
        if size > offset {
            file.seek(offset);
            text = file
                .get_buffer((size - offset) as i64)
                .get_string_from_utf8();
            stdin.set("_tap_offset", &(size as i64).to_variant());
        }
        file.close();
    }
    if text.is_empty() {
        if !alive {
            eof(stdin);
        }
        return;
    }
    let mut all = stdin.get("_tap_partial").stringify().to_string();
    all.push_str(&text.to_string());
    let mut lines = all.split('\n');
    let tail = lines.next_back().unwrap_or_default();
    stdin.set("_tap_partial", &tail.to_variant());
    for line in lines.filter(|s| !s.trim().is_empty()) {
        stdin.call("_run", vslice![line]);
    }
}
#[godot_api(secondary)]
impl GSSimServerFrameNode {
    #[func]
    fn split_statements(line: GString) -> PackedStringArray {
        split(&line, true)
    }
    #[func]
    fn tokenize(statement: GString) -> PackedStringArray {
        split(&statement, false)
    }
    #[func]
    fn _first_token(statement: GString) -> GString {
        let trimmed = statement.strip_edges().to_string();
        GString::from(trimmed.split(' ').next().unwrap_or_default())
    }
    #[func(gd_self)]
    fn execute(
        this: Gd<Self>,
        line: GString,
        #[opt(default=Opt(None::<Obj>))] ctx_template: Opt<Option<Obj>>,
    ) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "execute");
        execute(&mut this.upcast(), &line, ctx_template.0.as_ref())
    }
    #[func(gd_self)]
    fn enqueue(this: Gd<Self>, line: GString) {
        let console = this.upcast::<Object>();
        let buffer = console.get("_buffer");
        for part in parts(&console, &line).as_slice() {
            buffer.call("append", vslice![*part]);
        }
    }
    #[func(gd_self)]
    fn _execute_one(this: Gd<Self>, line: GString, ctx_template: Option<Obj>) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_execute_one");
        statement(&mut this.upcast(), &line, ctx_template.as_ref())
    }
    #[func(gd_self)]
    fn _build_context(
        this: Gd<Self>,
        name: GString,
        args: PackedStringArray,
        template: Option<Obj>,
    ) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_build_context");
        context(&mut this.upcast(), &name, &args, template.as_ref())
    }
    #[func(gd_self)]
    fn _read_tap(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_read_tap");
        tap(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _collect(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_collect");
        collect(&mut this.upcast());
    }
}
