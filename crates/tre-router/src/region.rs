use std::future::Future;
use std::marker::PhantomData;
use std::rc::Rc;

use giong_web::{Req, Response, Router};
use tre_core::TreError;
use tre_ssr::HtmlWriter;

use crate::{route_form_action, FormFields};

const PATCH_TYPE: &str = "application/vnd.tre.region+html; charset=utf-8";
const PATCH_SET_TYPE: &str = "application/vnd.tre.regions+html; charset=utf-8";

/// A keyed and revisioned HTML region backed by the same typed data on GET and POST.
pub struct Region<T> {
    name: &'static str,
    key: fn(&T) -> i64,
    revision: fn(&T) -> i64,
    render: fn(&mut HtmlWriter, &T),
}

/// The identity and committed revision of a region removed by a mutation.
pub struct RegionRemoval<T> {
    key: i64,
    revision: i64,
    data: PhantomData<fn() -> T>,
}

impl<T> RegionRemoval<T> {
    /// Creates a removal for a nonnegative key and revision.
    pub const fn new(key: i64, revision: i64) -> Self {
        assert!(key >= 0 && revision >= 0, "invalid region removal identity");
        Self { key, revision, data: PhantomData }
    }
}

impl<T> Region<T> {
    /// Declares the region's identity and renderer. Keys and revisions must be nonnegative.
    pub const fn new(
        name: &'static str,
        key: fn(&T) -> i64,
        revision: fn(&T) -> i64,
        render: fn(&mut HtmlWriter, &T),
    ) -> Self {
        assert!(!name.is_empty(), "a Tre region must have a name");
        Self { name, key, revision, render }
    }

    /// Renders the region's stable identity and current contents into the page.
    pub fn write(&self, out: &mut HtmlWriter, data: &T) {
        self.write_element(out, data, false);
    }

    /// Emits a region to insert into its mounted list, ordered by numeric key.
    pub fn write_insertion(&self, out: &mut HtmlWriter, data: &T) {
        self.write_element(out, data, true);
    }

    /// Mounts the list that receives insertions for this region in the current browser scope.
    pub fn write_list(&self, out: &mut HtmlWriter, children: impl FnOnce(&mut HtmlWriter)) {
        out.push_raw("<div data-tre-region-list=\"");
        out.push_text(self.name);
        out.push_raw("\">");
        children(out);
        out.push_raw("</div>");
    }

    fn write_element(&self, out: &mut HtmlWriter, data: &T, insert: bool) {
        out.push_raw("<div");
        self.write_identity(out, (self.key)(data), (self.revision)(data));
        if insert {
            out.push_raw(" data-tre-insert");
        }
        out.push_raw(">");
        (self.render)(out, data);
        out.push_raw("</div>");
    }

    /// Emits an inert marker so older responses cannot restore the removed region.
    pub fn write_removal(&self, out: &mut HtmlWriter, removal: &RegionRemoval<T>) {
        out.push_raw("<template");
        self.write_identity(out, removal.key, removal.revision);
        out.push_raw(" data-tre-remove></template>");
    }

    fn write_identity(&self, out: &mut HtmlWriter, key: i64, revision: i64) {
        out.push_raw(" data-tre-region=\"");
        out.push_text(self.name);
        out.push_raw("\" data-tre-key=\"");
        out.push_raw(&key.to_string());
        out.push_raw("\" data-tre-revision=\"");
        out.push_raw(&revision.to_string());
        out.push_raw("\"");
    }
}

/// One typed projection from an action result into a rendered region.
pub struct RegionProjection<T> {
    name: &'static str,
    operation: &'static str,
    write: fn(&mut HtmlWriter, &T),
}

impl<T> RegionProjection<T> {
    pub const fn new<U>(region: &Region<U>, write: fn(&mut HtmlWriter, &T)) -> Self {
        Self { name: region.name, operation: "replace", write }
    }

    /// Declares a projection that removes its target.
    pub const fn removal<U>(region: &Region<U>, write: fn(&mut HtmlWriter, &T)) -> Self {
        Self { name: region.name, operation: "remove", write }
    }

    /// Declares a projection that inserts into its target list.
    pub const fn insertion<U>(region: &Region<U>, write: fn(&mut HtmlWriter, &T)) -> Self {
        Self { name: region.name, operation: "insert", write }
    }
}

/// A native Rust form action and the regions rendered from its result.
pub struct RegionAction<T: 'static> {
    handler: &'static str,
    route: &'static str,
    max_body_bytes: usize,
    regions: &'static [RegionProjection<T>],
}

impl<T: 'static> RegionAction<T> {
    pub const fn new(
        handler: &'static str,
        route: &'static str,
        max_body_bytes: usize,
        regions: &'static [RegionProjection<T>],
    ) -> Self {
        assert!(regions.len() >= 2, "a region set must contain at least two regions");
        let mut left = 0;
        while left < regions.len() {
            let mut right = left + 1;
            while right < regions.len() {
                assert!(!same_name(regions[left].name, regions[right].name), "duplicate action region");
                right += 1;
            }
            left += 1;
        }
        Self { handler, route, max_body_bytes, regions }
    }

    /// Reports the region dependencies from the same declaration used to mount the action.
    pub fn manifest(&self) -> serde_json::Value {
        serde_json::json!({
            "version": 1,
            "route": self.route,
            "method": "POST",
            "handler": self.handler,
            "regions": self.regions.iter().map(|region| region.name).collect::<Vec<_>>(),
            "operations": self.regions.iter().map(|region| {
                serde_json::json!({"region": region.name, "op": region.operation})
            }).collect::<Vec<_>>(),
        })
    }

    /// Renders the declared regions in order from a single action result.
    pub fn mount<S, Action, Submitted>(&'static self, router: Router<S>, action: Action) -> Router<S>
    where
        S: 'static,
        Action: Fn(Req<S>, FormFields) -> Submitted + 'static,
        Submitted: Future<Output = Result<T, TreError>> + 'static,
    {
        self.mount_to(router, action, same_path)
    }

    /// Mounts an action whose native form returns to a different local page.
    pub fn mount_to<S, Action, Submitted>(
        &'static self,
        router: Router<S>,
        action: Action,
        destination: fn(&Req<S>) -> String,
    ) -> Router<S>
    where
        S: 'static,
        Action: Fn(Req<S>, FormFields) -> Submitted + 'static,
        Submitted: Future<Output = Result<T, TreError>> + 'static,
    {
        route_patch_action(router, self.route, self.max_body_bytes, action, PATCH_SET_TYPE, destination, move |out, data| {
            for region in self.regions {
                (region.write)(out, data);
            }
        })
    }
}

const fn same_name(left: &str, right: &str) -> bool {
    let l = left.as_bytes();
    let r = right.as_bytes();
    if l.len() != r.len() { return false; }
    let mut n = 0;
    while n < l.len() {
        if l[n] != r[n] { return false; }
        n += 1;
    }
    true
}

/// Generates a native route mount and its manifest from a typed mapping to rendering regions.
/// A plain field replaces its region. `insert(field)` renders a new list entry.
/// `remove(field)` expects a `RegionRemoval` of that region's type.
///
/// ```compile_fail,E0308
/// use giong_web::Req;
/// use tre_core::TreError;
/// use tre_router::{region_action, FormFields, Region};
/// struct Outcome { line: u32, summary: u64 }
/// static LINE: Region<u32> = Region::new("line", |_| 0, |_| 0, |_, _| {});
/// static SUMMARY: Region<u64> = Region::new("summary", |_| 0, |_| 0, |_, _| {});
/// async fn save(_: Req<()>, _: FormFields) -> Result<Outcome, TreError> { unreachable!() }
/// region_action! { ACTION, mount(()), "/cart", 4096, save => Outcome {
///     LINE => line, SUMMARY => line,
/// } }
/// ```
///
/// ```compile_fail,E0080
/// use giong_web::Req;
/// use tre_core::TreError;
/// use tre_router::{region_action, FormFields, Region};
/// struct Outcome { line: u32 }
/// static LINE: Region<u32> = Region::new("line", |_| 0, |_| 0, |_, _| {});
/// async fn save(_: Req<()>, _: FormFields) -> Result<Outcome, TreError> { unreachable!() }
/// region_action! { ACTION, mount(()), "/cart", 4096, save => Outcome {
///     LINE => line, LINE => line,
/// } }
/// ```
///
/// ```compile_fail,E0308
/// use giong_web::Req;
/// use tre_core::TreError;
/// use tre_router::{region_action, FormFields, Region, RegionRemoval};
/// struct Outcome { removed: RegionRemoval<u64>, summary: u64 }
/// static LINE: Region<u32> = Region::new("line", |_| 0, |_| 0, |_, _| {});
/// static SUMMARY: Region<u64> = Region::new("summary", |_| 0, |_| 0, |_, _| {});
/// async fn save(_: Req<()>, _: FormFields) -> Result<Outcome, TreError> { unreachable!() }
/// region_action! { ACTION, mount(()), "/cart", 4096, save => Outcome {
///     LINE => remove(removed), SUMMARY => summary,
/// } }
/// ```
///
/// ```compile_fail,E0308
/// use giong_web::Req;
/// use tre_core::TreError;
/// use tre_router::{region_action, FormFields, Region};
/// struct Outcome { line: u32, summary: u64 }
/// static LINE: Region<u32> = Region::new("line", |_| 0, |_| 0, |_, _| {});
/// static SUMMARY: Region<u64> = Region::new("summary", |_| 0, |_| 0, |_, _| {});
/// async fn save(_: Req<()>, _: FormFields) -> Result<Outcome, TreError> { unreachable!() }
/// region_action! { ACTION, mount(()), "/cart", 4096, save => Outcome {
///     LINE => insert(summary), SUMMARY => summary,
/// } }
/// ```
#[macro_export]
macro_rules! region_action {
    (
        $contract:ident, $mount:ident($state:ty), $route:expr, $limit:expr, $handler:path $(, redirect = $destination:path)? => $result:ty {
            $($region:path => $field:ident $(($argument:ident))?),+ $(,)?
        }
    ) => {
        static $contract: $crate::RegionAction<$result> = $crate::RegionAction::new(
            stringify!($handler), $route, $limit,
            &[$($crate::region_action!(@projection $region, $result, $field $(($argument))?)),+],
        );
        fn $mount(router: ::giong_web::Router<$state>) -> ::giong_web::Router<$state> {
            $crate::region_action!(@mount $contract, router, $handler $(, $destination)?)
        }
    };
    (@projection $region:path, $result:ty, remove($field:ident)) => {
        $crate::RegionProjection::removal(&$region, |out, data: &$result| $region.write_removal(out, &data.$field))
    };
    (@projection $region:path, $result:ty, insert($field:ident)) => {
        $crate::RegionProjection::insertion(&$region, |out, data: &$result| $region.write_insertion(out, &data.$field))
    };
    (@projection $region:path, $result:ty, $field:ident) => {
        $crate::RegionProjection::new(&$region, |out, data: &$result| $region.write(out, &data.$field))
    };
    (@mount $contract:ident, $router:ident, $handler:path, $destination:path) => {
        $contract.mount_to($router, $handler, $destination)
    };
    (@mount $contract:ident, $router:ident, $handler:path) => {
        $contract.mount($router, $handler)
    };
}

/// Mounts one progressive HTML form whose successful mutation returns the data for one region.
/// Native submissions redirect to the same page. Enhanced submissions receive the region HTML.
pub fn route_region_action<S, T, Action, Submitted>(
    router: Router<S>,
    pattern: &str,
    max_body_bytes: usize,
    region: &'static Region<T>,
    action: Action,
) -> Router<S>
where
    S: 'static,
    T: 'static,
    Action: Fn(Req<S>, FormFields) -> Submitted + 'static,
    Submitted: Future<Output = Result<T, TreError>> + 'static,
{
    route_patch_action(router, pattern, max_body_bytes, action, PATCH_TYPE, same_path, |out, data| region.write(out, data))
}

fn same_path<S>(req: &Req<S>) -> String {
    req.path().to_owned()
}

fn route_patch_action<S, T, Action, Submitted>(
    router: Router<S>,
    pattern: &str,
    max_body_bytes: usize,
    action: Action,
    content_type: &'static str,
    destination: fn(&Req<S>) -> String,
    render: impl Fn(&mut HtmlWriter, &T) + Copy + 'static,
) -> Router<S>
where
    S: 'static,
    T: 'static,
    Action: Fn(Req<S>, FormFields) -> Submitted + 'static,
    Submitted: Future<Output = Result<T, TreError>> + 'static,
{
    let action = Rc::new(action);
    route_form_action(router, pattern, max_body_bytes, move |req, fields| {
        let enhanced = req.header_str("x-tre-partial") == Some("1");
        let native_path = (!enhanced).then(|| {
            let path = destination(&req);
            if path.starts_with('/') && !path.starts_with("//")
                && !path.bytes().any(|byte| byte.is_ascii_control() || byte == b'\\')
            {
                path
            } else {
                "/".to_owned()
            }
        });
        let action = action.clone();
        async move {
            match (action(req, fields).await, native_path) {
                (Ok(data), None) => {
                    let mut out = HtmlWriter::with_capacity(512);
                    render(&mut out, &data);
                    Ok(Response::new(200)
                        .header("content-type", content_type)
                        .header("cache-control", "no-store")
                        .body(out.into_bytes()))
                }
                (Ok(_), Some(path)) => Ok(Response::new(303)
                    .header("location", &path)
                    .header("cache-control", "no-store")),
                (Err(error), None) => Err(error),
                (Err(error), Some(path)) => Ok(native_error(&path, error)),
            }
        }
    })
}

fn native_error(path: &str, error: TreError) -> Response {
    let mut out = HtmlWriter::with_capacity(384);
    out.doctype_head("Submission failed", &[], "");
    out.push_raw("<main><h1>Submission failed</h1><p role=\"alert\">");
    out.push_text(&error.what);
    out.push_raw("</p><p><a href=\"");
    out.push_text(path);
    out.push_raw("\">Reload the form</a></p></main>");
    out.end_document(None);
    Response::new(error.status)
        .header("content-type", "text/html; charset=utf-8")
        .header("cache-control", "no-store")
        .body(out.into_bytes())
}
