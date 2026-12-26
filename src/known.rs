//! What well-known names mean: engine events, input, randomness, timers and so on.
//!
//! This is the part to extend when VibeLens reads something too literally.

use crate::lang::Lang;
use crate::reader::{Call, Ctx, Kind, last_part, name, p};
use crate::words::{Arg, Phrase, humanise};
use tree_sitter::Node;

/// Phrases that are already a full fact, so "is true" must not be added.
pub fn is_statement_of_fact(key: &str) -> bool {
    matches!(
        key,
        "equal"
            | "not_equal"
            | "less"
            | "greater"
            | "at_most"
            | "at_least"
            | "is_in"
            | "not_in"
            | "and"
            | "or"
            | "is_true"
            | "is_not_true"
            | "not_fact"
            | "says_yes"
            | "says_no"
            | "missing"
            | "exists"
            | "matches"
            | "key_held"
            | "key_pressed"
            | "key_released"
            | "contains"
            | "on_floor"
            | "yes"
            | "no"
            | "tagged"
            | "touching"
            | "group_member"
    )
}

/// Engine base classes that deserve a plain description.
pub fn base(raw: &str) -> Option<&'static str> {
    Some(match raw {
        "MonoBehaviour" | "NetworkBehaviour" | "AActor" | "Actor" | "Node" | "Node2D" | "Node3D" => "b_object",
        "CharacterBody2D" | "CharacterBody3D" | "KinematicBody2D" | "ACharacter" | "APawn" => "b_character",
        "RigidBody2D" | "RigidBody3D" => "b_physics",
        "Area2D" | "Area3D" => "b_area",
        "StaticBody2D" | "StaticBody3D" => "b_solid",
        "Sprite2D" | "AnimatedSprite2D" | "Sprite" => "b_picture",
        "Control" | "CanvasLayer" | "UUserWidget" => "b_interface",
        "ScriptableObject" | "Resource" => "b_data",
        _ => return None,
    })
}

/// Functions the engine calls by itself.
pub fn event(ctx: &Ctx, title: &str, class: Option<&str>) -> Option<Phrase> {
    let short = last_part(title);
    let key = match ctx.lang {
        Lang::Other(_) => return None,
        Lang::GdScript => match short {
            "_ready" | "_enter_tree" => "ev_start",
            "_init" => "ev_created",
            "_process" => "ev_frame",
            "_physics_process" => "ev_physics",
            "_input" | "_unhandled_input" | "_unhandled_key_input" | "_gui_input" => "ev_input",
            "_draw" => "ev_draw",
            "_exit_tree" => "ev_removed",
            _ => {
                let rest = short.strip_prefix("_on_").or_else(|| short.strip_prefix("on_"))?;
                return Some(p("ev_named").with("x", name(rest)));
            }
        },
        Lang::CSharp if Some(short) == class => "ev_created",
        Lang::CSharp if ctx.unity => match short {
            "Awake" => "ev_created",
            "Start" => "ev_start",
            "Update" => "ev_frame",
            "FixedUpdate" => "ev_physics",
            "LateUpdate" => "ev_frame_end",
            "OnCollisionEnter" | "OnCollisionEnter2D" | "OnTriggerEnter" | "OnTriggerEnter2D" => "ev_touch",
            "OnCollisionExit" | "OnCollisionExit2D" | "OnTriggerExit" | "OnTriggerExit2D" => "ev_untouch",
            "OnDestroy" => "ev_removed",
            "OnGUI" => "ev_draw",
            "OnMouseDown" => "ev_clicked",
            _ => return None,
        },
        Lang::CSharp => match short {
            "Main" => "ev_main",
            "_Ready" => "ev_start",
            "_Process" => "ev_frame",
            "_PhysicsProcess" => "ev_physics",
            _ => return None,
        },
        Lang::Cpp => match short {
            "main" | "WinMain" => "ev_main",
            "BeginPlay" | "setup" => "ev_start",
            "Tick" => "ev_frame",
            "EndPlay" => "ev_removed",
            _ if Some(short) == class => "ev_created",
            _ if title.contains("::") && title.split("::").next() == Some(short) => "ev_created",
            _ => return None,
        },
        Lang::Lua => match title {
            "love.load" => "ev_start_game",
            "love.update" => "ev_frame",
            "love.draw" => "ev_draw",
            "love.keypressed" => "ev_key",
            "love.keyreleased" => "ev_key_up",
            "love.mousepressed" => "ev_mouse",
            _ => return None,
        },
        Lang::Python => match short {
            "__init__" => "ev_created",
            "main" if class.is_none() => "ev_main",
            _ => return None,
        },
        Lang::Rust => match short {
            "main" if class.is_none() => "ev_main",
            "drop" => "ev_removed",
            _ => return None,
        },
        Lang::JavaScript | Lang::TypeScript | Lang::Tsx | Lang::Html => match short {
            "constructor" => "ev_created",
            "preload" => "ev_preload",
            _ => return None,
        },
    };
    Some(p(key))
}

/// Calls that say "when this happens, do that".
pub fn event_call(ctx: &Ctx, c: &Call) -> Option<(Kind, Phrase)> {
    let steps = |n: &Node| ctx.arg(*n);
    let phrase = match (c.name.as_str(), &c.args[..]) {
        ("addEventListener", [ev, f, ..]) => match ctx.arg(*f) {
            f if f.key() == Some("steps_below") => p("when").with("x", event_words(ctx, *ev)),
            f => p("when_run").with("x", event_words(ctx, *ev)).with("f", f),
        },
        ("on" | "once", [ev, f, ..]) if c.obj.is_some() => match ctx.arg(*f) {
            f if f.key() == Some("steps_below") => p("when").with("x", event_words(ctx, *ev)),
            f => p("when_run").with("x", event_words(ctx, *ev)).with("f", f),
        },
        ("setTimeout", [f, ms]) => match steps(f) {
            f if f.key() == Some("steps_below") => p("after_ms").with("n", ctx.expr(*ms)),
            f => p("after_ms_run").with("n", ctx.expr(*ms)).with("f", f),
        },
        ("setInterval", [f, ms]) => match steps(f) {
            f if f.key() == Some("steps_below") => p("every_ms").with("n", ctx.expr(*ms)),
            f => p("every_ms_run").with("n", ctx.expr(*ms)).with("f", f),
        },
        ("requestAnimationFrame", [f]) => match steps(f) {
            f if f.key() == Some("steps_below") => p("next_frame"),
            f => p("next_frame_run").with("f", f),
        },
        ("connect" | "Connect", [f, ..]) if c.obj.is_some() => {
            let what = c.obj.clone()?;
            match ctx.arg(*f) {
                f if f.key() == Some("steps_below") => p("when").with("x", what),
                f => p("when_run").with("x", what).with("f", f),
            }
        }
        _ => return None,
    };
    Some((Kind::Event, phrase))
}

fn event_words(ctx: &Ctx, n: Node) -> Arg {
    let raw = ctx.text(n).trim_matches(|c| matches!(c, '"' | '\'' | '`'));
    let key = match raw {
        "keydown" | "keypress" => "e_keydown",
        "keyup" => "e_keyup",
        "click" => "e_click",
        "mousedown" | "pointerdown" => "e_mousedown",
        "mouseup" | "pointerup" => "e_mouseup",
        "mousemove" | "pointermove" => "e_mousemove",
        "touchstart" => "e_touchstart",
        "touchend" => "e_touchend",
        "resize" => "e_resize",
        "load" | "DOMContentLoaded" => "e_load",
        _ => return name(raw),
    };
    p(key).into()
}

/// `await` on a timer is just waiting.
pub fn waiting(ctx: &Ctx, inner: Node) -> Option<Phrase> {
    let t = ctx.text(inner);
    let at = t.find("create_timer(")? + "create_timer(".len();
    let len = t[at..].find([')', ','])?;
    Some(p("wait_seconds").with("n", simple(&t[at..at + len])))
}

fn simple(raw: &str) -> Arg {
    let raw = raw.trim();
    if raw.starts_with(|c: char| c.is_ascii_digit()) { Arg::Value(raw.into()) } else { name(raw) }
}

fn logged(ctx: &Ctx, c: &Call) -> Option<Phrase> {
    let is_log = matches!(
        (c.obj_text.as_str(), c.name.as_str()),
        (
            "",
            "print"
                | "println!"
                | "eprintln!"
                | "print!"
                | "printf"
                | "prints"
                | "push_error"
                | "push_warning"
                | "info!"
                | "warn!"
                | "error!"
                | "debug!"
                | "warn"
                | "printerr"
                | "print_debug"
        ) | ("console", "log" | "info" | "warn" | "error" | "debug" | "trace" | "table" | "dir")
            | ("Debug", "Log" | "LogWarning" | "LogError")
            | ("Console", "WriteLine" | "Write")
    );
    let godot = c.obj_text == "GD" && (c.name.starts_with("Print") || c.name.starts_with("Push"));
    if !is_log && !godot {
        return None;
    }
    if c.name.ends_with('!') {
        let inside = c.args.first().map_or("", |a| ctx.text(*a));
        let inside = inside.get(1..inside.len().saturating_sub(1)).unwrap_or("");
        return Some(p("log").with("x", ctx.format_text(inside)));
    }
    if c.args.is_empty() {
        return Some(p("log_blank"));
    }
    Some(p("log").with("x", list(ctx, c)))
}

fn list(ctx: &Ctx, c: &Call) -> Arg {
    let mut items: Vec<Arg> = c.args.iter().map(|a| ctx.arg(*a)).collect();
    if items.len() == 1 { items.remove(0) } else { Arg::List(items) }
}

/// Known calls standing alone as an instruction.
pub fn statement(ctx: &Ctx, c: &Call) -> Option<Phrase> {
    if let Some(l) = logged(ctx, c) {
        return Some(l);
    }
    let e = |i: usize| ctx.expr(c.args[i]);
    let on = c.obj.clone();
    let n = c.args.len();
    Some(match (c.obj_text.as_str(), c.name.as_str(), n) {
        ("console", "clear", 0) => p("log_clear"),
        // The usual helper of this name in web projects counts in milliseconds.
        ("", "wait" | "sleep" | "delay", 1) if ctx.is_script() => p("wait_ms").with("n", e(0)),
        ("time", "sleep", 1) | ("task", "wait", 1) | ("", "wait" | "sleep" | "WaitForSeconds", 1) => {
            p("wait_seconds").with("n", e(0))
        }
        ("", "queue_free" | "free", 0) => p("remove_self"),
        (_, "queue_free", 0) => p("remove").with("x", on?),
        ("" | "GameObject" | "Object", "Destroy", 1) => p("remove").with("x", e(0)),
        ("" | "GameObject" | "Object", "Destroy", 2) => p("remove_after").with("x", e(0)).with("n", e(1)),
        ("" | "GameObject" | "Object", "Instantiate", 1) => p("spawn").with("x", e(0)),
        ("" | "GameObject" | "Object", "Instantiate", 2..) => p("spawn_at").with("x", e(0)).with("at", e(1)),
        (_, "move_and_slide", _) => p("move_slide"),
        ("", "StartCoroutine", 1) => p("start_background").with("x", e(0)),
        ("", "emit_signal", 1) => p("announce").with("x", signal_name(ctx, c.args[0])),
        ("", "emit_signal", 2..) => {
            let rest: Vec<Arg> = c.args[1..].iter().map(|a| ctx.expr(*a)).collect();
            p("announce_with").with("x", signal_name(ctx, c.args[0])).with("args", Arg::List(rest))
        }
        (_, "emit", 0) if on.is_some() => p("announce").with("x", on?),
        (_, "emit", _) if on.is_some() && ctx.lang == Lang::GdScript => {
            p("announce_with").with("x", on?).with("args", list(ctx, c))
        }
        ("", "add_child", 1) => p("add_to_game").with("x", e(0)),
        ("", "add_to_group", 1) => p("join_group").with("x", e(0)),
        ("table", "insert", 2) => p("add_to").with("x", e(1)).with("list", e(0)),
        (_, "append" | "push" | "push_back" | "Add" | "push_front" | "add" | "unshift" | "emplace_back", 1)
            if on.is_some() =>
        {
            p("add_to").with("x", e(0)).with("list", on?)
        }
        (_, "pop" | "pop_back", 0) if on.is_some() => p("take_last").with("list", on?),
        (_, "shift" | "pop_front", 0) if on.is_some() => p("take_first").with("list", on?),
        (_, "remove" | "erase" | "Remove", 1) if on.is_some() => p("take_out").with("x", e(0)).with("list", on?),
        (_, "clear" | "Clear", 0) if on.is_some() => p("empty_out").with("list", on?),
        ("", "alert", 1) => p("tell_player").with("x", e(0)),
        (o, "change_scene_to_file" | "change_scene", 1) if o.contains("tree") => p("go_scene").with("x", e(0)),
        ("SceneManager", "LoadScene", 1..) => p("go_scene").with("x", e(0)),
        (o, "quit", _) if o.contains("tree") => p("quit"),
        ("Application", "Quit", _) | ("love.event", "quit", _) | ("pygame", "quit", _) => p("quit"),
        ("sys" | "process", "exit", _) => p("quit_program"),
        ("pygame.display", "flip" | "update", _) => p("show_picture"),
        ("", "super", _) => p("usual_setup"),
        ("super()", "__init__", _) => p("usual_setup"),
        ("super" | "base", _, _) => p("usual_way").with("x", name(c.name.clone())),
        (_, "preventDefault", 0) => p("prevent_default"),
        _ => return None,
    })
}

fn signal_name(ctx: &Ctx, n: Node) -> Arg {
    name(ctx.text(n).trim_matches(['"', '\'', '&']))
}

/// Known calls used as a value.
pub fn value(ctx: &Ctx, c: &Call) -> Option<Arg> {
    let e = |i: usize| ctx.expr(c.args[i]);
    let on = c.obj.clone();
    let n = c.args.len();
    let math =
        matches!(c.obj_text.as_str(), "" | "math" | "Math" | "Mathf" | "std" | "FMath" | "MathF" | "pygame.math");
    let phrase = match (c.obj_text.as_str(), c.name.as_str(), n) {
        // Chance.
        ("" | "random", "randint" | "randi_range" | "randf_range" | "uniform" | "randrange", 2)
        | ("math" | "love.math", "random", 2)
        | ("Random" | "UnityEngine.Random", "Range", 2)
        | ("FMath", "RandRange" | "FRandRange", 2) => p("random_between").with("a", e(0)).with("b", e(1)),
        ("Math" | "math" | "random" | "love.math", "random", 0) | ("", "randf" | "random", 0) => p("random_0_1"),
        ("math" | "love.math", "random", 1) => p("random_between").with("a", Arg::Value("1".into())).with("b", e(0)),
        ("random" | "", "choice", 1) => p("random_pick").with("x", e(0)),
        (_, "pick_random", 0) if on.is_some() => p("random_pick").with("x", on?),

        // Input.
        (_, "is_action_pressed" | "is_key_pressed" | "isDown" | "GetKey" | "GetButton" | "IsKeyDown", 1)
            if input(c) || c.name == "is_action_pressed" =>
        {
            p("key_held").with("x", key_name(ctx, c.args[0]))
        }
        (_, "is_action_just_pressed" | "GetKeyDown" | "GetButtonDown" | "IsKeyPressed", 1) => {
            p("key_pressed").with("x", key_name(ctx, c.args[0]))
        }
        (_, "is_action_just_released" | "GetKeyUp" | "GetButtonUp", 1) => {
            p("key_released").with("x", key_name(ctx, c.args[0]))
        }
        ("Input", "get_axis", 2) => p("push_between").with("a", e(0)).with("b", e(1)),
        ("Input", "GetAxis" | "GetAxisRaw", 1) => p("push_along").with("x", e(0)),
        ("Input", "get_vector", 4) => p("push_direction"),
        ("pygame.event", "get", 0) => p("player_input"),

        // Finding and making things.
        ("" | "GameObject" | "Object", "Instantiate", 1) => p("copy_of").with("x", e(0)),
        ("" | "GameObject" | "Object", "Instantiate", 2..) => p("copy_of_at").with("x", e(0)).with("at", e(1)),
        (_, "instantiate" | "Clone", 0) if on.is_some() => p("copy_of").with("x", on?),
        (o, "GetComponent" | "GetComponentInChildren", 0) => {
            let part = name(last_part(c.generic.as_deref()?));
            match on {
                Some(on) if o != "gameObject" => p("part_of").with("x", part).with("obj", on),
                _ => p("part").with("x", part),
            }
        }
        ("GameObject", "FindWithTag" | "FindGameObjectWithTag", 1) => p("tagged_object").with("x", e(0)),
        ("GameObject", "Find", 1) | ("document", "getElementById", 1) => p("named_object").with("x", e(0)),
        ("document", "querySelector", 1) => p("named_object").with("x", e(0)),
        ("", "get_node", 1) => p("node").with("x", e(0)),
        (_, "FindFirstChild" | "WaitForChild", 1) if on.is_some() => p("piece_of").with("x", e(0)).with("obj", on?),
        ("", "preload" | "load", 1) if ctx.lang == Lang::GdScript => p("loaded_file").with("x", e(0)),
        ("love.graphics", "newImage", 1) | ("pygame.image", "load", 1) => p("loaded_picture").with("x", e(0)),

        // Places and sums.
        (_, "Vector2" | "Vector3" | "Vec2" | "Vec3" | "FVector" | "Vector2i" | "Vector3i", 2 | 3) => {
            p("point").with("items", list(ctx, c))
        }
        ("Vector3" | "Vector2", "new", 2 | 3) => p("point").with("items", list(ctx, c)),
        ("Vector3" | "Vector2" | "math" | "FVector", "Distance" | "dist" | "Dist", 2) => {
            p("distance").with("a", e(0)).with("b", e(1))
        }
        (_, "distance_to" | "distanceTo", 1) if on.is_some() => p("distance").with("a", on?).with("b", e(0)),
        ("Vector3" | "Vector2", "MoveTowards", 3) => p("step_towards").with("a", e(0)).with("b", e(1)).with("n", e(2)),
        (_, "abs" | "Abs", 1) if math => p("absolute").with("x", e(0)),
        (_, "sqrt" | "Sqrt", 1) if math => p("square_root").with("x", e(0)),
        (_, "floor" | "Floor" | "FloorToInt", 1) if math => p("round_down").with("x", e(0)),
        (_, "ceil" | "Ceil" | "CeilToInt" | "Ceiling", 1) if math => p("round_up").with("x", e(0)),
        (_, "round" | "Round" | "RoundToInt", 1) if math => p("rounded").with("x", e(0)),
        (_, "min" | "Min" | "mini" | "minf", 2..) if math => p("smallest").with("items", list(ctx, c)),
        (_, "max" | "Max" | "maxi" | "maxf", 2..) if math => p("largest").with("items", list(ctx, c)),
        (_, "clamp" | "Clamp" | "clampi" | "clampf", 3) if math => {
            p("kept_between").with("x", e(0)).with("a", e(1)).with("b", e(2))
        }

        // Turning one thing into another.
        ("", "str" | "String" | "tostring", 1) => p("as_text").with("x", e(0)),
        ("String", "from", 1) if ctx.lang == Lang::Rust => return Some(e(0)),
        ("", "int" | "parseInt", 1) | ("int", "Parse", 1) => p("as_whole").with("x", e(0)),
        ("", "float" | "Number" | "parseFloat" | "tonumber", 1) | ("float", "Parse", 1) => {
            p("as_number").with("x", e(0))
        }
        ("", "len", 1) => p("size").with("x", e(0)),
        (_, "size" | "len" | "length" | "count", 0) if on.is_some() => p("size").with("x", on?),
        (_, "to_string" | "ToString" | "to_owned" | "clone" | "copy" | "duplicate" | "unwrap", 0) if on.is_some() => {
            return on;
        }

        // Questions.
        (_, "includes" | "contains" | "has" | "Contains" | "ContainsKey" | "contains_key", 1) if on.is_some() => {
            p("contains").with("list", on?).with("x", e(0))
        }
        ("" | "self", "is_on_floor", 0) => p("on_floor"),
        (_, "CompareTag", 1) if on.is_some() => p("tagged").with("x", on?).with("tag", e(0)),
        (_, "is_in_group", 1) if on.is_some() => p("group_member").with("x", on?).with("tag", e(0)),
        (_, "colliderect", 1) if on.is_some() => p("touching").with("a", on?).with("b", e(0)),
        ("super()" | "super" | "base", _, _) => return None,
        _ => return None,
    };
    Some(phrase.into())
}

fn input(c: &Call) -> bool {
    c.obj_text.to_ascii_lowercase().contains("input") || c.obj_text.contains("keyboard") || c.obj_text.is_empty()
}

/// `KeyCode.Space`, `"jump"` and `pygame.K_UP` as a key the player knows.
fn key_name(ctx: &Ctx, n: Node) -> Arg {
    let raw = ctx.text(n);
    if raw.starts_with(['"', '\'']) {
        return ctx.expr(n);
    }
    let last = last_part(raw);
    let last = last.strip_prefix("KEY_").or_else(|| last.strip_prefix("K_")).unwrap_or(last);
    Arg::Value(format!("“{}”", humanise(last)))
}

pub fn property(obj: &str, prop: &str) -> Option<Arg> {
    Some(match (obj, prop) {
        ("Time", "deltaTime" | "fixedDeltaTime") => p("frame_time").into(),
        ("Math" | "math", "PI" | "pi") => Arg::Value("π".into()),
        ("math", "huge") => p("infinity").into(),
        ("Quaternion", "identity") => p("no_turn").into(),
        ("KeyCode", k) => Arg::Value(format!("“{}”", humanise(k))),
        ("pygame", k) if k.starts_with("K_") => Arg::Value(format!("“{}”", humanise(&k[2..]))),
        _ => return None,
    })
}
