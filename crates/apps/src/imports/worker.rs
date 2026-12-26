//! The import job worker.
//!
//! A job is processed by exactly one worker at a time: the worker holds a session-level
//! Postgres advisory lock (`import_job:<id>`) on one pooled connection that it keeps for the
//! whole job and closes after it, so a running import counts against the process's connection
//! limit (and only one runs at a time per process). If that process dies, Postgres drops the
//! connection and the lock, and the next worker pass (any instance) finds the job still
//! `running`, takes the lock and resumes after the last committed chunk. Jobs of one app run one
//! after another.
//!
//! A process that is asked to stop finishes the chunk it is on and puts the job back in the queue,
//! where another instance continues it after the last chunk. That is ordinary and never counts as
//! a stopped worker.
//!
//! Each resume is recorded (audit `app.import.resumed`). A job whose worker already stopped
//! [`MAX_RESUMES`] + 1 times is marked `failed` instead of being resumed again: a job that
//! keeps taking its process down (a deploy is fine, a crash loop is not) must not stall every
//! other request of the server that runs it.

use std::sync::OnceLock;
use std::time::Duration;

use accounts_core::models::ActorKind;
use accounts_core::repo::audit;
use accounts_core::{ApiError, ApiResult, AppState};
use serde_json::Value;
use sqlx::pool::PoolConnection;
use sqlx::{Connection, PgConnection, Postgres};
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;
use uuid::Uuid;

use super::JobRecord;
use super::engine::{CHUNK_ROWS, JobCtx, process_chunk, rebuild_state, summary};
use super::input::ImportOptions;

static WAKE: OnceLock<Notify> = OnceLock::new();

fn notifier() -> &'static Notify {
    WAKE.get_or_init(Notify::new)
}

/// Wakes the worker of this process (a job was just queued).
pub(crate) fn wake() {
    notifier().notify_one();
}

/// How often the worker looks for jobs queued by other instances or left behind by a crash.
const POLL: Duration = Duration::from_secs(2);

/// How many times a job left `running` by a stopped worker is resumed.
pub const MAX_RESUMES: i64 = 2;

/// What a job says when its worker stopped too often.
const STOPPED_TOO_OFTEN: &str = "The worker processing this import stopped (the server restarted or crashed) more than twice while it ran, so it was not resumed again. Rows reported with an outcome were imported; re-submit the file to import the rest (rows already imported match their accounts), and report it with `silicon-accounts report` if it happens again.";

/// Whether this process was asked to stop (a dropped sender counts as asked).
fn stopping(stop: &watch::Receiver<bool>) -> bool {
    *stop.borrow() || stop.has_changed().is_err()
}

/// Starts the worker loop. It ends by itself once `stop` turns true: the running job stops after
/// its current chunk and goes back to the queue.
pub fn spawn_worker(state: AppState, mut stop: watch::Receiver<bool>) -> JoinHandle<()> {
    tokio::spawn(async move {
        while !stopping(&stop) {
            // Each pass runs in its own task: even a panic can't stop the worker.
            let pass_state = state.clone();
            let pass_stop = stop.clone();
            match tokio::spawn(async move { run_until(&pass_state, &pass_stop).await }).await {
                Ok(Ok(0)) => {}
                Ok(Ok(n)) => tracing::info!(jobs = n, "import worker finished jobs"),
                Ok(Err(e)) => tracing::error!(error = %e, "import worker pass failed"),
                Err(e) => tracing::error!(error = %e, "import worker pass crashed"),
            }
            tokio::select! {
                _ = notifier().notified() => {}
                _ = tokio::time::sleep(POLL) => {}
                _ = stop.wait_for(|stop| *stop) => {}
            }
        }
    })
}

const LOCK_KEY: &str = "hashtextextended('import_job:' || $1::text, 0)";

/// Processes every job that is queued or was left `running` by a dead worker, one after
/// another, and returns how many it finished. The background worker calls this in a loop; tests
/// call it directly to run imports synchronously.
pub async fn run_pending_jobs(state: &AppState) -> ApiResult<usize> {
    let (_keep, never) = watch::channel(false);
    run_until(state, &never).await
}

async fn run_until(state: &AppState, stop: &watch::Receiver<bool>) -> ApiResult<usize> {
    let mut done = 0;
    let running: Vec<Uuid> = sqlx::query_scalar(
        "select id from import_jobs where status = 'running' order by created_at, id",
    )
    .fetch_all(&state.db)
    .await?;
    for id in running {
        if stopping(stop) {
            return Ok(done);
        }
        // Dedicate the connection only once locked: a pass every POLL while another worker runs
        // this job must not close a pooled connection, and an unlocked one holds nothing.
        let mut conn = state.db.acquire().await?;
        let locked: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "select pg_try_advisory_lock({LOCK_KEY})"
        )))
        .bind(id)
        .fetch_one(&mut *conn)
        .await?;
        if !locked {
            // Another worker is on it.
            continue;
        }
        dedicate(&mut conn);
        let job = sqlx::query_as::<_, JobRecord>(sqlx::AssertSqlSafe(format!(
            "select {} from import_jobs where id = $1 and status = 'running'",
            super::JOB_COLUMNS
        )))
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?;
        match job {
            Some(job) => {
                if resume_or_fail(&mut conn, &job).await? {
                    tracing::warn!(job_id = %id, app_id = %job.app_id, "resuming an import job a stopped worker left running");
                    run_guarded(state, conn, job, stop).await;
                } else {
                    tracing::error!(job_id = %id, app_id = %job.app_id, "an import job stopped its worker too often; marked failed");
                    release(conn, id).await;
                }
                done += 1;
            }
            None => release(conn, id).await,
        }
    }
    while !stopping(stop) {
        // A pass (every POLL) with nothing claimable must not dedicate, and so close, a pooled
        // connection. Same filter as claim_next.
        let queued: bool = sqlx::query_scalar(
            "select exists (select 1 from import_jobs j where j.status = 'queued' \
               and not exists (select 1 from import_jobs r where r.app_id = j.app_id and r.status = 'running'))",
        )
        .fetch_one(&state.db)
        .await?;
        if !queued {
            break;
        }
        let mut conn = state.db.acquire().await?;
        dedicate(&mut conn);
        let Some(job) = claim_next(&mut conn).await? else {
            let _ = conn.close().await;
            break;
        };
        run_guarded(state, conn, job, stop).await;
        done += 1;
    }
    Ok(done)
}

/// Records a resume of a job a stopped worker left `running` (committed before any work, so
/// it counts even if this attempt dies too) — or, past [`MAX_RESUMES`], marks it failed.
/// Returns whether to resume.
async fn resume_or_fail(conn: &mut PgConnection, job: &JobRecord) -> ApiResult<bool> {
    let job_id = job.id.to_string();
    let resumes: i64 = sqlx::query_scalar(
        "select count(*) from audit_log where app_id = $1 and action = 'app.import.resumed' and target_id = $2",
    )
    .bind(&job.app_id)
    .bind(&job_id)
    .fetch_one(&mut *conn)
    .await?;
    if resumes >= MAX_RESUMES {
        sqlx::query(
            "update import_jobs set status = 'failed', finished_at = now(), error = $2 where id = $1 and status = 'running'",
        )
        .bind(job.id)
        .bind(STOPPED_TOO_OFTEN)
        .execute(&mut *conn)
        .await?;
        audit::record(
            conn,
            &audit::AuditEntry {
                target_kind: Some("import_job"),
                target_id: Some(&job_id),
                app_id: Some(&job.app_id),
                details: serde_json::json!({"resumes": resumes, "processed_rows": job.processed_rows}),
                ..audit::AuditEntry::new(ActorKind::System, None, "app.import.failed")
            },
        )
        .await?;
        return Ok(false);
    }
    audit::record(
        conn,
        &audit::AuditEntry {
            target_kind: Some("import_job"),
            target_id: Some(&job_id),
            app_id: Some(&job.app_id),
            details: serde_json::json!({"resume": resumes + 1, "processed_rows": job.processed_rows}),
            ..audit::AuditEntry::new(ActorKind::System, None, "app.import.resumed")
        },
    )
    .await?;
    Ok(true)
}

/// What a job says when the task processing it crashed.
const CRASHED: &str = "Silicon Accounts hit an internal error while importing this file, so the job stopped. Rows reported with an outcome were imported; re-submit the file to import the rest (rows already imported match their accounts).";

/// Runs a job in its own task, so a panic can't take the worker (or other jobs) down: the job is
/// marked failed instead of being resumed, and failing, forever.
async fn run_guarded(
    state: &AppState,
    conn: PoolConnection<Postgres>,
    job: JobRecord,
    stop: &watch::Receiver<bool>,
) {
    let id = job.id;
    let task_state = state.clone();
    let task_stop = stop.clone();
    let task = tokio::spawn(async move {
        let mut conn = conn;
        run_job(&task_state, &mut conn, job, &task_stop).await;
        release(conn, id).await;
    });
    if let Err(e) = task.await {
        tracing::error!(job_id = %id, error = %e, "import job task crashed");
        let _ = sqlx::query(
            "update import_jobs set status = 'failed', finished_at = now(), error = $2 where id = $1 and status = 'running'",
        )
        .bind(id)
        .bind(CRASHED)
        .execute(&state.db)
        .await;
    }
}

/// The connection holds session state from here on (the job's lock, planner settings): it is closed
/// after the job, also when the job panics, and never goes back to the pool.
fn dedicate(conn: &mut PoolConnection<Postgres>) {
    conn.close_on_drop();
}

async fn release(mut conn: PoolConnection<Postgres>, id: Uuid) {
    let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
        "select pg_advisory_unlock({LOCK_KEY})"
    )))
    .bind(id)
    .execute(&mut *conn)
    .await;
    let _ = conn.close().await;
}

/// Claims the oldest queued job whose app has no running job, taking its lock before anyone
/// can see it as running.
async fn claim_next(conn: &mut PgConnection) -> ApiResult<Option<JobRecord>> {
    let mut tx = conn.begin().await?;
    // One claim at a time: otherwise a claim not yet committed as running is invisible to the
    // "no running job of this app" check below, and another worker starts the app's next job.
    sqlx::query("select pg_advisory_xact_lock(hashtextextended('import_claim', 0))")
        .execute(&mut *tx)
        .await?;
    let id: Option<Uuid> = sqlx::query_scalar(
        "select j.id from import_jobs j where j.status = 'queued' \
           and not exists (select 1 from import_jobs r where r.app_id = j.app_id and r.status = 'running') \
         order by j.created_at, j.id limit 1 for update skip locked",
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(id) = id else {
        tx.rollback().await?;
        return Ok(None);
    };
    let locked: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "select pg_try_advisory_lock({LOCK_KEY})"
    )))
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if !locked {
        tx.rollback().await?;
        return Ok(None);
    }
    let job = sqlx::query_as::<_, JobRecord>(sqlx::AssertSqlSafe(format!(
        "update import_jobs set status = 'running', started_at = coalesce(started_at, now()) where id = $1 returning {}",
        super::JOB_COLUMNS
    )))
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(job))
}

/// Runs a job to completion; any failure marks it `failed` with a precise reason.
async fn run_job(
    state: &AppState,
    conn: &mut PgConnection,
    job: JobRecord,
    stop: &watch::Receiver<bool>,
) {
    let id = job.id;
    if let Err(e) = process_job(state, conn, &job, stop).await {
        tracing::error!(job_id = %id, app_id = %job.app_id, error = %e, "import job failed");
        let reason = e.message.clone();
        let _ = sqlx::query(
            "update import_jobs set status = 'failed', finished_at = now(), error = $2 where id = $1",
        )
        .bind(id)
        .bind(reason)
        .execute(&mut *conn)
        .await;
    }
}

async fn process_job(
    state: &AppState,
    conn: &mut PgConnection,
    job: &JobRecord,
    stop: &watch::Receiver<bool>,
) -> ApiResult<()> {
    let options: ImportOptions = serde_json::from_value(job.options.clone()).unwrap_or_default();
    let ctx = JobCtx {
        job_id: job.id,
        app_id: job.app_id.clone(),
        options,
        today: accounts_core::timefmt::today_utc(),
        iris_base_url: state.settings.iris_base_url.clone(),
        photo_url_prefix: accounts_core::pfp::photo_url_prefix(&state.settings),
        saved_photo_url_prefix: accounts_core::pfp::saved_photo_url_prefix(&state.settings),
    };
    // This connection runs the same few statements hundreds of times while the tables they read
    // grow by up to 100k rows. A generic plan cached while the tables were small (sequential
    // scans) would make every later chunk slower; custom plans follow the current table sizes.
    // The connection is dedicated to this job and closed after it, so the setting dies with it.
    sqlx::query("set plan_cache_mode = force_custom_plan")
        .execute(&mut *conn)
        .await?;
    let mut st = rebuild_state(conn, &ctx).await?;
    let started = std::time::Instant::now();
    tracing::info!(
        job_id = %job.id, app_id = %job.app_id, total_rows = job.total_rows,
        resumed_after_row = st.last_row, dry_run = ctx.options.dry_run,
        "import job started"
    );
    loop {
        if stopping(stop) {
            // Every chunk so far is committed: another instance continues after the last one.
            sqlx::query(
                "update import_jobs set status = 'queued' where id = $1 and status = 'running'",
            )
            .bind(job.id)
            .execute(&mut *conn)
            .await?;
            tracing::info!(
                job_id = %job.id, app_id = %job.app_id, after_row = st.last_row,
                "this server is stopping; the import job went back to the queue"
            );
            return Ok(());
        }
        let chunk: Vec<(i32, Value)> = sqlx::query_as(
            "select row_number, input from import_job_rows where job_id = $1 and row_number > $2 \
             order by row_number limit $3",
        )
        .bind(job.id)
        .bind(st.last_row)
        .bind(CHUNK_ROWS)
        .fetch_all(&mut *conn)
        .await?;
        let (Some(first), Some(last)) = (chunk.first().map(|c| c.0), chunk.last().map(|c| c.0))
        else {
            break;
        };
        let mut attempt = 0;
        loop {
            match process_chunk(conn, &ctx, &mut st, &chunk).await {
                Ok(()) => break,
                Err(e) if e.is_server_error() && attempt < 2 => {
                    attempt += 1;
                    tracing::warn!(job_id = %job.id, rows = %format!("{first}-{last}"), error = %e, "retrying an import chunk");
                    tokio::time::sleep(Duration::from_millis(500 * attempt)).await;
                }
                Err(e) if e.is_server_error() => {
                    // The cause is logged by ApiError::internal; the job says what it means.
                    return Err(ApiError {
                        message: format!(
                            "Silicon Accounts hit an internal error while importing rows {first} to {last}, so the job stopped there. Rows before {first} were imported; re-submit the file to import the rest (rows already imported match their accounts)."
                        ),
                        ..e
                    });
                }
                Err(e) => {
                    return Err(ApiError {
                        message: format!(
                            "Rows {first} to {last} could not be imported: {}",
                            e.message
                        ),
                        ..e
                    });
                }
            }
        }
    }
    sqlx::query(
        "update import_jobs set status = 'completed', finished_at = now(), processed_rows = total_rows, counts = $2 \
         where id = $1",
    )
    .bind(job.id)
    .bind(serde_json::to_value(st.counts)?)
    .execute(&mut *conn)
    .await?;
    tracing::info!(
        job_id = %job.id, app_id = %job.app_id, total_rows = job.total_rows,
        duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        "import job completed"
    );
    let (actor_kind, actor_id) = if job.created_by == "app" {
        (ActorKind::App, job.app_id.clone())
    } else {
        (ActorKind::Account, job.created_by.clone())
    };
    let _ = audit::record(
        conn,
        &audit::AuditEntry {
            target_kind: Some("import_job"),
            target_id: Some(&job.id.to_string()),
            app_id: Some(&job.app_id),
            details: summary(&ctx, &st.counts),
            ..audit::AuditEntry::new(actor_kind, Some(&actor_id), "app.import.completed")
        },
    )
    .await;
    Ok(())
}
