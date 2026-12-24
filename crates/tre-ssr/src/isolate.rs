use std::cell::RefCell;
use std::rc::Rc;

use rquickjs::function::{Args, IntoArgs};
use rquickjs::{Context, FromJs, Function, Runtime};
use tre_core::{TreCode, TreError};

/// Track B Per-Worker JS Isolate (`!Send` by design, matches Gióng thread-per-core workers).
///
/// Used only for dynamic UI components that depend on third-party JS/NPM libraries
/// which cannot be lowered to Track A zero-JS Rust AOT templates.
#[derive(Clone)]
pub struct WorkerJsIsolate {
    runtime: Rc<RefCell<Runtime>>,
    context: Rc<RefCell<Context>>,
}

impl WorkerJsIsolate {
    /// Creates a sandboxed QuickJS isolate pinned to the current Gióng worker thread.
    pub fn new(memory_limit_bytes: usize, max_stack_bytes: usize) -> Result<Self, TreError> {
        let rt = Runtime::new().map_err(|e| {
            TreError::from_code(TreCode::Q0202, format!("failed to init QuickJS isolate: {e}"))
        })?;
        rt.set_memory_limit(memory_limit_bytes);
        rt.set_max_stack_size(max_stack_bytes);
        let ctx = Context::full(&rt).map_err(|e| {
            TreError::from_code(TreCode::Q0202, format!("failed to init QuickJS context: {e}"))
        })?;
        Ok(Self {
            runtime: Rc::new(RefCell::new(rt)),
            context: Rc::new(RefCell::new(ctx)),
        })
    }

    /// Evaluates a sandboxed JS render script and returns the rendered HTML string.
    pub fn render_js(&self, script: &str) -> Result<String, TreError> {
        let _rt_guard = self.runtime.borrow();
        let ctx = self.context.borrow();
        ctx.with(|c| {
            c.eval::<String, _>(script).map_err(|e| {
                TreError::from_code(TreCode::Q0202, format!("QuickJS SSR eval failed: {e}"))
            })
        })
    }

    /// Invokes a named global render function `fn_name(jsonProps)` inside the isolate.
    pub fn call_render_fn(&self, fn_name: &str, json_props: &str) -> Result<String, TreError> {
        let call = format!(
            "(function(){{ return String({fn_name}({json_props})); }})()"
        );
        self.render_js(&call)
    }

    /// Calls an installed global function with typed arguments, without evaluating source.
    pub fn call<A, R>(&self, name: &str, args: A) -> Result<R, TreError>
    where
        A: for<'js> IntoArgs<'js>,
        R: for<'js> FromJs<'js>,
    {
        let _rt_guard = self.runtime.borrow();
        self.context.borrow().with(|ctx| {
            ctx.globals().get::<_, Function<'_>>(name)
                .and_then(|function| function.call(args))
                .map_err(|error| TreError::from_code(TreCode::Q0202, format!("QuickJS call to {name} failed: {error}")))
        })
    }

    /// Calls a global function with typed arguments followed by a decoded JSON value.
    pub fn call_with_json<A, R>(&self, name: &str, args: A, json: Vec<u8>) -> Result<R, TreError>
    where
        A: for<'js> IntoArgs<'js>,
        R: for<'js> FromJs<'js>,
    {
        let _rt_guard = self.runtime.borrow();
        self.context.borrow().with(|ctx| {
            let apply = || {
                let function = ctx.globals().get::<_, Function<'_>>(name)?;
                let mut arguments = Args::new(ctx.clone(), args.num_args() + 1);
                args.into_args(&mut arguments)?;
                arguments.push_arg(ctx.json_parse(json)?)?;
                arguments.apply(&function)
            };
            apply().map_err(|error: rquickjs::Error| {
                TreError::from_code(TreCode::Q0202, format!("QuickJS call to {name} failed: {error}"))
            })
        })
    }

    /// Drains all queued JS Promise microtasks inside this worker's QuickJS runtime.
    pub fn drain_pending_jobs(&self) -> Result<usize, TreError> {
        let rt = self.runtime.borrow();
        let mut count = 0;
        loop {
            let ran = rt.execute_pending_job().map_err(|e| {
                TreError::from_code(TreCode::Q0202, format!("QuickJS microtask failed: {e:?}"))
            })?;
            if !ran {
                break;
            }
            count += 1;
        }
        Ok(count)
    }
}
