use giong_web::{Req, Response};
use subtle::ConstantTimeEq;
use tre_core::manifest::SessionPolicy;
use tre_core::{TreCode, TreError};
use tre_router::postgres::Pool;

const CSRF: &str = "__tre_csrf";
const ANONYMOUS_MAX_AGE: u32 = 15 * 60;
const SESSION_MAX_AGE: u32 = 8 * 60 * 60;

pub(crate) struct Session {
    token: String,
    pub(crate) csrf: String,
    pub(crate) user: Option<i64>,
}

impl Session {
    pub(crate) fn populate(&self, context: &mut tre_ssr::AotRenderContext) {
        context
            .dynamics
            .insert("@tre-csrf".into(), self.csrf.clone());
    }
}

pub(crate) fn built_in_action(policy: SessionPolicy) -> bool {
    matches!(policy, SessionPolicy::Login | SessionPolicy::Logout)
}

pub(crate) fn after_login() -> String {
    std::env::var("TRE_AUTH_AFTER_LOGIN")
        .ok()
        .filter(|path| {
            path.starts_with('/')
                && !path.starts_with("//")
                && !path.contains('\\')
                && !path.bytes().any(|byte| byte <= b' ' || byte == 127)
        })
        .unwrap_or_else(|| "/".into())
}

fn unavailable() -> TreError {
    TreError::from_code(TreCode::Q0304, "Session database is unavailable")
}

pub(crate) async fn read<S>(db: &Pool, req: &Req<S>) -> Result<Option<Session>, TreError> {
    let Some(token) = cookie(req) else {
        return Ok(None);
    };
    crate::postgres_before(
        crate::postgres_deadline(),
        db.query_opt(
            "SELECT csrf_token, user_id FROM tre_auth_sessions \
         WHERE token_hash = digest($1::text, 'sha256') AND expires_at > now()",
            &[&token],
        ),
    )
    .await?
    .map(|row| {
        Ok(Session {
            token: token.to_owned(),
            csrf: row.get(0).map_err(|_| unavailable())?,
            user: row.get(1).map_err(|_| unavailable())?,
        })
    })
    .transpose()
}

pub(crate) async fn anonymous(db: &Pool) -> Result<Session, TreError> {
    let row = crate::postgres_before(
        crate::postgres_deadline(),
        db.query_one(
            "WITH secret AS (SELECT encode(gen_random_bytes(32), 'hex') AS token), \
         expired AS (DELETE FROM tre_auth_sessions WHERE token_hash IN \
           (SELECT token_hash FROM tre_auth_sessions WHERE expires_at <= now() \
            ORDER BY expires_at LIMIT 32 FOR UPDATE SKIP LOCKED)), \
         saved AS (INSERT INTO tre_auth_sessions (token_hash, csrf_token, expires_at) \
           SELECT digest(token, 'sha256'), encode(gen_random_bytes(32), 'hex'), \
             now() + make_interval(secs => $1::integer) FROM secret RETURNING csrf_token) \
         SELECT token, csrf_token FROM secret CROSS JOIN saved",
            &[&(ANONYMOUS_MAX_AGE as i32)],
        ),
    )
    .await?;
    Ok(Session {
        token: row.get(0).map_err(|_| unavailable())?,
        csrf: row.get(1).map_err(|_| unavailable())?,
        user: None,
    })
}

pub(crate) async fn login(
    db: &Pool,
    session: &Session,
    email: &str,
    password: &str,
) -> Result<Option<Session>, TreError> {
    let email = email.trim().to_ascii_lowercase();
    if email.is_empty() || email.len() > 254 || !(8..=72).contains(&password.len()) {
        return Ok(None);
    }
    let deadline = crate::postgres_deadline();
    // Count attempts before password verification so concurrent workers share the limit.
    let account = crate::postgres_before(
        deadline,
        db.query_opt(
            "UPDATE tre_auth_users SET \
           attempts = CASE WHEN attempt_window <= now() THEN 1 ELSE attempts + 1 END, \
           attempt_window = CASE WHEN attempt_window <= now() THEN now() + interval '15 minutes' \
                                 ELSE attempt_window END \
         WHERE email = $1 AND (attempt_window <= now() OR attempts < 10) RETURNING id",
            &[&email],
        ),
    )
    .await?;
    let Some(account) = account else {
        return Ok(None);
    };
    let user: i64 = account.get(0).map_err(|_| unavailable())?;
    let row = crate::postgres_before(
        deadline,
        db.query_opt(
            "WITH account AS (UPDATE tre_auth_users SET attempts = 0 WHERE id = $1::bigint \
           AND password_hash = crypt($2::text, password_hash) RETURNING id), \
         previous AS (DELETE FROM tre_auth_sessions USING account \
           WHERE token_hash = digest($3::text, 'sha256') AND user_id IS NULL \
             AND expires_at > now() RETURNING account.id), \
         secret AS (SELECT id, encode(gen_random_bytes(32), 'hex') AS token FROM previous), \
         saved AS (INSERT INTO tre_auth_sessions (token_hash, csrf_token, user_id, expires_at) \
           SELECT digest(token, 'sha256'), encode(gen_random_bytes(32), 'hex'), id, \
             now() + make_interval(secs => $4::integer) FROM secret RETURNING csrf_token) \
         SELECT token, csrf_token FROM secret CROSS JOIN saved",
            &[&user, &password, &session.token, &(SESSION_MAX_AGE as i32)],
        ),
    )
    .await?;
    row.map(|row| {
        Ok(Session {
            token: row.get(0).map_err(|_| unavailable())?,
            csrf: row.get(1).map_err(|_| unavailable())?,
            user: Some(user),
        })
    })
    .transpose()
}

pub(crate) async fn logout(db: &Pool, session: &Session) -> Result<(), TreError> {
    crate::postgres_before(
        crate::postgres_deadline(),
        db.execute(
            "DELETE FROM tre_auth_sessions WHERE token_hash = digest($1::text, 'sha256')",
            &[&session.token],
        ),
    )
    .await
    .map(|_| ())
}

pub(crate) fn check_csrf(
    session: &Session,
    fields: &mut tre_router::FormFields,
) -> Result<(), TreError> {
    let valid = fields.remove(CSRF).is_some_and(|value| {
        value.len() == session.csrf.len()
            && bool::from(value.as_bytes().ct_eq(session.csrf.as_bytes()))
    });
    if valid {
        Ok(())
    } else {
        Err(TreError::from_code(
            TreCode::Q0303,
            "Form session token is missing or invalid",
        ))
    }
}

pub(crate) fn redirect(path: &str) -> Response {
    private(Response::new(303).header("location", path))
}

pub(crate) fn private(response: Response) -> Response {
    response
        .remove_header("cache-control")
        .header("cache-control", "private, no-store")
}

fn local_http<S>(req: &Req<S>) -> bool {
    std::env::var("TRE_AUTH_LOCAL_HTTP").as_deref() == Ok("1")
        && req.peer_addr().is_some_and(|addr| addr.ip().is_loopback())
        && req
            .header_str("host")
            .is_some_and(|host| matches!(host.split(':').next(), Some("localhost" | "127.0.0.1")))
}

fn cookie_name<S>(req: &Req<S>) -> &'static str {
    if local_http(req) {
        "tre_local_session"
    } else {
        "__Host-tre_session"
    }
}

fn cookie<S>(req: &Req<S>) -> Option<&str> {
    let mut matches = req.header_str("cookie")?.split(';').filter_map(|part| {
        let (key, value) = part.trim().split_once('=')?;
        (key == cookie_name(req)).then_some(value)
    });
    let token = matches.next()?;
    (matches.next().is_none()
        && token.len() == 64
        && token.bytes().all(|byte| byte.is_ascii_hexdigit()))
    .then_some(token)
}

pub(crate) fn write_cookie<S>(
    req: &Req<S>,
    response: Response,
    session: Option<&Session>,
) -> Response {
    let (token, lifetime) = session.map_or(("", 0), |session| {
        let lifetime = if session.user.is_some() {
            SESSION_MAX_AGE
        } else {
            ANONYMOUS_MAX_AGE
        };
        (session.token.as_str(), lifetime)
    });
    let secure = if local_http(req) { "" } else { "; Secure" };
    response.header(
        "set-cookie",
        format!(
            "{}={token}; Path=/; Max-Age={lifetime}; HttpOnly; SameSite=Lax{secure}",
            cookie_name(req)
        ),
    )
}

pub(crate) struct Layer;

impl<A: crate::ReleaseApp> giong_web::Middleware<crate::ReleaseState<A>> for Layer {
    async fn call(
        &self,
        mut req: Req<crate::ReleaseState<A>>,
        next: giong_web::Next<'_, crate::ReleaseState<A>>,
    ) -> Result<Response, giong_web::Error> {
        let policy = req
            .route()
            .and_then(|route| req.state().release.bundle.manifest.routes.get(route))
            .and_then(|meta| meta.session);
        let Some(policy) = policy else {
            return Ok(next.run(req).await);
        };
        let session = {
            let Some(db) = req.state().app.session_database() else {
                return Ok(private(tre_router::tre_error_response(&unavailable())));
            };
            read(db, &req).await
        };
        let session = match session {
            Ok(session) => session,
            Err(error) => return Ok(private(tre_router::tre_error_response(&error))),
        };
        let safe = matches!(req.method(), "GET" | "HEAD");
        if policy == SessionPolicy::Logout && safe {
            return Ok(private(Response::new(405).header("allow", "POST")));
        }
        if policy == SessionPolicy::Login
            && session
                .as_ref()
                .is_some_and(|session| session.user.is_some())
        {
            return Ok(redirect(&after_login()));
        }
        if policy != SessionPolicy::Login
            && !session
                .as_ref()
                .is_some_and(|session| session.user.is_some())
        {
            return Ok(redirect("/login"));
        }
        if let Some(session) = session {
            req.set_extension(session);
        }
        Ok(private(next.run(req).await))
    }
}
