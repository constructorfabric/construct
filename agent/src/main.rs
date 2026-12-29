use std::process::ExitCode;

use construct_agent::autostart;

const USAGE: &str = "usage: construct-agent <command>

commands:
  install-service    start the agent at every login and start it now
  ensure-service     install-service, unless it is installed for this binary already
  uninstall-service  stop the agent and remove it from login
  status             ask the running agent for its status
  backfill           send the prompts already collected to Construct (costs a model call each):
                     backfill [--days N] [--limit N] [--dry-run]
  memory-check       run the memory check on the connected model and print a line for each case and
                     type of entity, then the verdict and the tokens used (many model calls on
                     your own quota); the agent must be running
  run                run the agent in the foreground (the service runs this)
  mcp                serve the person's memory, Time tracker, suggestions and chats, read-only, to
                     a tool such as Claude Code, as an MCP server on stdin and stdout; the agent
                     must be running
  mcp --chat         serve the Time tracker's tool to the app's own chat on Claude Code, the same
                     way; the app starts it, and a person has no use for it";

fn main() -> ExitCode {
    let cmd = std::env::args().nth(1);
    let result = match cmd.as_deref() {
        Some("install-service") => install(),
        Some("ensure-service") => ensure(),
        Some("uninstall-service") => uninstall(),
        Some("status") => return status(),
        Some("backfill") => return backfill(&std::env::args().skip(2).collect::<Vec<_>>()),
        Some("memory-check") => return memory_check(),
        Some("run") => run_in_foreground(),
        Some("scratch-run") => run_scratch(),
        #[cfg(target_os = "macos")]
        Some("memory-worker") => {
            construct_agent::vault::worker::initialize().and_then(|()| run_in_foreground())
        }
        Some("mcp") => return mcp(&std::env::args().skip(2).collect::<Vec<_>>()),
        Some("-h" | "--help" | "help") => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Run the agent. On a Mac the agent runs on a thread of its own and the main thread keeps the
/// system's run loop going, which is how the program is told what application is in front.
#[cfg(target_os = "macos")]
fn run_in_foreground() -> std::io::Result<()> {
    // The main thread's stack size, which the agent was written for.
    let worker = std::thread::Builder::new().stack_size(8 << 20).spawn(|| {
        use construct_agent::{mac_signals, vault};
        if vault::worker_root().is_some() {
            run()
        } else {
            repoint_memory_servers();
            vault::service::run(vault::macos::MacStorage::default(), || {
                (
                    mac_signals::screen_locked_or_off(None),
                    mac_signals::idle_seconds(),
                )
            })
        }
    })?;
    construct_agent::mac_signals::run_main_loop_until(|| worker.is_finished());
    worker
        .join()
        .unwrap_or_else(|_| Err(std::io::Error::other("the agent stopped unexpectedly")))
}

#[cfg(not(target_os = "macos"))]
fn run_in_foreground() -> std::io::Result<()> {
    run()
}

/// Run the throwaway agent of the memory check. Its files are under a folder the check made for it,
/// and it holds nothing of the person's, so on a Mac it runs without the encrypted volume. It
/// refuses any other data folder, so it cannot open the person's profile unprotected.
fn run_scratch() -> std::io::Result<()> {
    let own = construct_agent::ipc::absolute_env_path("XDG_DATA_HOME")
        .and_then(|data| {
            data.parent()?
                .file_name()?
                .to_str()
                .map(|name| name.starts_with("cb-mc-"))
        })
        .unwrap_or(false);
    if !own {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "scratch-run is for the memory check's own folder only",
        ));
    }
    run_on_agent_thread()
}

#[cfg(target_os = "macos")]
fn run_on_agent_thread() -> std::io::Result<()> {
    let worker = std::thread::Builder::new().stack_size(8 << 20).spawn(run)?;
    construct_agent::mac_signals::run_main_loop_until(|| worker.is_finished());
    worker
        .join()
        .unwrap_or_else(|_| Err(std::io::Error::other("the agent stopped unexpectedly")))
}

#[cfg(not(target_os = "macos"))]
fn run_on_agent_thread() -> std::io::Result<()> {
    run()
}

/// What still starts the agent of the app under its old name now starts this one. The supervisor
/// does it: a memory worker runs only once memory is unlocked.
#[cfg(target_os = "macos")]
fn repoint_memory_servers() {
    let Ok(exe) = agent_exe() else {
        return;
    };
    // `agent_exe` answers only a path that is valid UTF-8.
    let exe = exe.to_string_lossy().into_owned();
    // The other tools' commands take seconds, and the agent does not wait for them.
    std::thread::spawn(move || {
        construct_agent::codex_mcp::CodexMemory::of_this_agent(exe.clone()).repoint();
        if let Some(home) = std::env::home_dir() {
            construct_agent::claude_app_mcp::ClaudeAppMemory::of_this_agent(&home, exe.clone())
                .repoint();
        }
        construct_agent::claude_mcp::ClaudeMemory::new(
            construct_agent::claude_code::Search::from_env(),
            exe,
        )
        .repoint();
    });
}

/// The path of this binary, which the service file must be able to hold.
fn agent_exe() -> std::io::Result<std::path::PathBuf> {
    let exe = std::env::current_exe()?.canonicalize()?;
    if exe.to_str().is_none() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "the path of the agent binary is not valid UTF-8; move it and try again",
        ));
    }
    Ok(exe)
}

fn install() -> std::io::Result<()> {
    autostart::current()?.install(&agent_exe()?)?;
    println!("installed and started {}", autostart::SERVICE_NAME);
    Ok(())
}

fn ensure() -> std::io::Result<()> {
    autostart::current()?.ensure(&agent_exe()?)?;
    println!("{} is registered", autostart::SERVICE_NAME);
    Ok(())
}

fn uninstall() -> std::io::Result<()> {
    autostart::current()?.uninstall()?;
    println!("removed {}", autostart::SERVICE_NAME);
    Ok(())
}

/// Bind the agent socket first (a second agent must fail here, before it touches the
/// database), serve it on a thread, start the database in the background so `status` never
/// waits for it, and stop the database on SIGTERM or SIGINT.
#[cfg(unix)]
// One sequence of start-up and shutdown steps; split it when a part grows its own logic.
#[allow(clippy::too_many_lines)]
fn run() -> std::io::Result<()> {
    use construct_agent::database::{self, Health, State};
    use construct_agent::follow::Stats;
    use construct_agent::host;
    use tokio::signal::unix::{SignalKind, signal};

    let socket = construct_agent::ipc::socket_path()?;
    let paths = database::Paths::from_env()?;
    let host_paths = host::Paths::from_env()?;
    let (health, construct_health) = (Health::default(), Health::default());
    construct_health.wait(database::reason::WAITING_FOR_DATABASE);
    let connectors = Stats::default();
    let activity = construct_agent::activity::Feed::new();
    // What the PM tells the agent in the chat: the urgent requests, with the uploads' erasure.
    let pm_store = construct_agent::records::data_dir()
        .ok()
        .map(|dir| construct_agent::activity::urgent::Urgent::open(&dir));
    if let Some(pm_store) = &pm_store {
        activity.set_urgent(pm_store.clone());
    }
    let settings = open_settings();
    let model_state = construct_agent::model::ModelState::for_agent(settings.as_ref());
    let dashboard = open_dashboard(settings.clone());
    // Built before the socket server: a chat answer runs on this runtime, driven by the
    // thread of its connection.
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    // Before the setup goes on and the socket answers: a memory that is locked as soon as it opens
    // stops the agent here, and a signal nobody listens for would end it with nothing put away.
    let (mut term, mut int) = rt.block_on(async {
        Ok::<_, std::io::Error>((
            signal(SignalKind::terminate())?,
            signal(SignalKind::interrupt())?,
        ))
    })?;
    let link = construct_agent::chat::Link::default();
    let manage = open_manage(settings.as_ref(), &link, &model_state);
    // A timed pause ends through the same guard as any other switch-on.
    if let Some(settings) = &settings {
        if let Some(manage) = manage.clone() {
            construct_agent::resume::spawn(settings.clone(), move |u| manage.apply_settings(u));
        } else {
            let direct = settings.clone();
            construct_agent::resume::spawn(settings.clone(), move |u| {
                direct.apply(u).map_err(|e| e.as_str().to_owned())
            });
        }
    }
    // The suggestions found in the records that come in; the pass runs on the agent's runtime.
    let suggest = open_suggest(settings.as_ref(), &model_state, rt.handle());
    if let (Some(suggest), Some(manage)) = (&suggest, &manage) {
        suggest.set_profile(std::sync::Arc::new(
            construct_agent::suggest::profile::HostProfile {
                link: link.clone(),
                manager: manage.clone(),
            },
        ));
    }
    let observer = combined_observer(manage.as_ref(), suggest.as_ref());
    let server = construct_agent::ipc::Server::bind(&socket)?
        .with_database(health.clone())
        .with_construct(construct_health.clone())
        .with_connectors(connectors.clone())
        .with_activity(activity.clone())
        .with_model(model_state.clone())
        .with_service(login_service());
    let server = match &settings {
        Some(settings) => server.with_memory(construct_agent::memory_tools::Memory::new(
            link.clone(),
            settings.clone(),
        )),
        None => server,
    };
    // Claude Code, the Claude app and Codex start this binary as the server of the person's memory.
    let server = match agent_exe() {
        Ok(exe) => {
            // `agent_exe` answers only a path that is valid UTF-8.
            let exe = exe.to_string_lossy().into_owned();
            let server = server.with_codex_memory(
                construct_agent::codex_mcp::CodexMemory::of_this_agent(exe.clone()),
            );
            let server = match std::env::home_dir() {
                Some(home) => server.with_claude_app_memory(
                    construct_agent::claude_app_mcp::ClaudeAppMemory::of_this_agent(
                        &home,
                        exe.clone(),
                    ),
                ),
                None => server,
            };
            server.with_claude_memory(construct_agent::claude_mcp::ClaudeMemory::new(
                construct_agent::claude_code::Search::from_env(),
                exe,
            ))
        }
        Err(e) => {
            eprintln!("claude memory unavailable: {e}");
            server
        }
    };
    let phones = open_phones(&rt);
    let server = match &phones {
        Some(phones) => server.with_phones(phones.clone()),
        None => server,
    };
    // Memory asks which profile entry a name of the Time tracker stands for, of the model.
    let matcher = settings.as_ref().and_then(|settings| {
        let gateway = construct_agent::activity::label::gateway(
            settings,
            &model_state,
            construct_agent::model::Flow::MemoryMatch,
        )?;
        Some(construct_agent::memory_match::Matcher::new(
            std::sync::Arc::new(gateway),
            settings.clone(),
            rt.handle().clone(),
        ))
    });
    let server = match &matcher {
        Some(matcher) => server.with_matcher(matcher.clone()),
        None => server,
    };
    let sync_dashboard = dashboard.clone();
    let mut sync_numbers = None;
    let (server, render_tool) = match dashboard {
        Some(dashboard) => {
            let numbers = construct_agent::dashboard_numbers::Numbers::new(
                activity.clone(),
                dashboard.clone(),
                rt.handle().clone(),
            );
            sync_numbers = Some(numbers.clone());
            // The suggestion Log my time counts the Time tracker the way the page does.
            if let Some(suggest) = &suggest {
                let tracker = numbers.clone();
                suggest.set_tracked(std::sync::Arc::new(
                    construct_agent::suggest::time_log::HostTracked {
                        read: Box::new(move || tracker.tracker_input()),
                        calendar: construct_agent::phone::sync::local_calendar(),
                    },
                ));
            }
            // The recommendations of the Time tracker: counted from the tracked time, worded by
            // the model of the person.
            let recommender = settings.as_ref().and_then(|settings| {
                let gateway = construct_agent::activity::label::gateway(
                    settings,
                    &model_state,
                    construct_agent::model::Flow::Recommendations,
                )?;
                Some(construct_agent::recommendation_cards::Recommender::new(
                    std::sync::Arc::new(gateway),
                    numbers.clone(),
                    rt.handle().clone(),
                ))
            });
            let server = match recommender {
                Some(recommender) => server.with_recommender(recommender),
                None => server,
            };
            let read = numbers.clone();
            let tool = construct_agent::chat::dashboard_view::tool(
                dashboard.clone(),
                std::sync::Arc::new(move |source| read.read_data(source)),
                construct_agent::chat::dashboard_view::Calendar::default(),
            );
            let server = server
                .with_numbers(numbers)
                .with_details(construct_agent::dashboard_details::Details::new(
                    activity.clone(),
                    dashboard.clone(),
                    settings.clone(),
                    rt.handle().clone(),
                ))
                .with_dashboard(dashboard);
            (server, Some(tool))
        }
        None => (server, None),
    };
    let server = match &suggest {
        Some(suggest) => server.with_suggest(suggest.clone()),
        None => server,
    };
    // The tools for the other apps open on this computer, where the system has a reader for them:
    // the chat on the model API has them in its list, and the chat on Claude Code reaches the same
    // tools, and the Time tracker's, through the agent's socket (`chat-tools`, `chat-tool-call`).
    let permit = settings.as_ref().map(|settings| {
        construct_agent::ax_tools::permit(settings.clone(), |browser, window| {
            construct_agent::browser_tabs::read_tab_of(
                &construct_agent::browser_tabs::Osascript,
                browser,
                window,
                construct_agent::browser_tabs::CALL_LIMIT,
            )
        })
    });
    let os_tools = construct_agent::ax_tools::host_tools(permit);
    // The socket is open to every program of the person, and these tools act in their other apps:
    // the socket serves them to the app's own server of the chat on Claude Code alone (a token that
    // only it is started with), and only while the chat runs on Claude Code.
    let on_claude_code = settings.clone();
    let access = construct_agent::ipc::ToolAccess::random(move || {
        on_claude_code
            .as_ref()
            .is_some_and(|s| s.harness() == construct_agent::settings::Harness::ClaudeCode)
    });
    let server = server.with_chat_tools(
        render_tool.iter().chain(&os_tools).cloned().collect(),
        access.clone(),
    );
    let (server, chat, setup) = with_chat(
        with_settings(server, settings.as_ref()),
        settings.as_ref(),
        rt.handle(),
        &link,
        manage.as_ref(),
        observer.clone(),
        &activity,
        render_tool,
        os_tools,
        &access,
        &model_state,
        &connectors,
    );
    if let (Some(phones), Some(chat)) = (&phones, &chat) {
        let live = construct_agent::phone::live::Live {
            chat: chat.clone(),
            link: link.clone(),
            dashboard: sync_dashboard,
            numbers: sync_numbers,
            suggest: suggest.clone(),
        };
        let mut engine = construct_agent::phone::sync::Engine::new(
            std::sync::Arc::new(live),
            construct_agent::phone::sync::local_calendar(),
        );
        if let Some(manage) = &manage {
            let (asking, counting) = (manage.clone(), manage.clone());
            engine = engine.with_erasing(
                std::sync::Arc::new(move || asking.erasing()),
                std::sync::Arc::new(move || counting.erasures()),
            );
        }
        rt.block_on(phones.set_sync(std::sync::Arc::new(engine)));
    }
    // The screen samples: the sampler runs on a thread of its own and takes none until the person
    // switches them on. Only a Mac gives the signals yet; any other computer reads as unsupported.
    let screen = settings.as_ref().and_then(|settings| {
        construct_agent::records::data_dir().ok().map(|dir| {
            construct_agent::screen::Screen::new(
                settings.clone(),
                &dir,
                construct_agent::screen::platform_signals(),
            )
        })
    });
    if let Some(screen) = &screen {
        screen.set_observer(activity.screen_observer());
    }
    let server = match &screen {
        Some(screen) => server.with_screen(screen.clone()),
        None => server,
    };
    let screen_alive = screen.as_ref().map(construct_agent::screen::Screen::spawn);
    // The looks at the front window at random moments: made only while the person has the screen
    // switch on; each keeps its time and the chat the window shows, and the text of the window is
    // let go. Nothing is sent, and no screenshot is taken.
    let chats = std::sync::Arc::new(construct_agent::chat_match::ChatIndex::new());
    activity.set_chats(std::sync::Arc::clone(&chats));
    if let Ok(dir) = construct_agent::records::data_dir() {
        // The chats stored so far: read on a thread of its own, as the files may be many.
        let chats = std::sync::Arc::clone(&chats);
        std::thread::spawn(move || chats.load(&construct_agent::records::FileSink::new(&dir)));
    }
    let look_times = construct_agent::records::data_dir()
        .ok()
        .map(|dir| construct_agent::looks::LookTimes::new(&dir));
    if let Some(times) = &look_times {
        times.set_observer(activity.look_observer());
    }
    // One reader of the front window for the looks and for the text reads: a read made a moment ago
    // serves the other, so the two never walk one window at the same moment.
    let window_text: std::sync::Arc<dyn construct_agent::looks::WindowText> =
        std::sync::Arc::new(construct_agent::screen_reads::SharedText::new(
            construct_agent::looks::platform_window_text(),
        ));
    let looks_alive = settings
        .as_ref()
        .zip(look_times.as_ref())
        .map(|(settings, times)| {
            construct_agent::looks::Looks::new(
                settings.clone(),
                construct_agent::screen::platform_signals(),
                std::sync::Arc::clone(&window_text),
                std::sync::Arc::clone(&chats),
                times.clone(),
            )
            .spawn()
        });
    // The window texts in the record store, and the reader that keeps them: it reads the window in
    // front only while the person has the screen switch on and is at the computer.
    let mut screen_reads_alive = None;
    let screen_texts = construct_agent::records::data_dir()
        .ok()
        .map(|dir| construct_agent::screen_text::ScreenTexts::new(&dir));
    // Every text kept from a window goes to the suggester, whole, as a chat message does, and to
    // the gatherer, which sends the lines that are new in it to the host as screen text records.
    let sent_records = construct_agent::records::data_dir()
        .ok()
        .map(|dir| construct_agent::sent_records::SentRecords::new(&dir));
    let records = settings
        .as_ref()
        .zip(screen_texts.as_ref())
        .zip(sent_records.as_ref())
        .map(|((settings, texts), sent)| {
            let records = construct_agent::screen_records::ScreenRecords::new(
                settings.clone(),
                texts.clone(),
                sent.clone(),
                link.clone(),
            );
            records.set_spend(model_state.spend().clone());
            records
        });
    let (records_observer, records_alive) = match records
        .as_ref()
        .map(construct_agent::screen_records::ScreenRecords::spawn)
    {
        Some((observer, alive)) => (Some(observer), Some(alive)),
        None => (None, None),
    };
    if let Some(texts) = &screen_texts {
        let suggester = suggest
            .as_ref()
            .map(construct_agent::suggest::Suggester::screen_text_observer);
        texts.set_observer(std::sync::Arc::new(move |read| {
            if let Some(observer) = &suggester {
                observer(read);
            }
            if let Some(observer) = &records_observer {
                observer(read);
            }
        }));
    }
    // What the person no longer allows to be read is forgotten: now, for what was kept before the
    // lists existed, and at every change of them.
    if let Some(settings) = &settings {
        construct_agent::forget::keep_forgetting(
            settings,
            screen_texts.clone(),
            suggest.clone(),
            records.clone(),
        );
    }
    let server = match (&settings, &screen_texts) {
        (Some(settings), Some(store)) => {
            let reads = construct_agent::screen_reads::ScreenReads::new(
                settings.clone(),
                construct_agent::screen::platform_signals(),
                std::sync::Arc::clone(&window_text),
                store.clone(),
            );
            screen_reads_alive = Some(reads.spawn());
            server.with_screen_reads(reads)
        }
        _ => server,
    };
    // What `memory-erase` clears besides the host's copy; the follower is given the handle below.
    let follow_erase = construct_agent::records::data_dir().ok().map(|dir| {
        let names = construct_agent::follow::source_names(&connectors::Registry::builtin());
        construct_agent::follow::Erase::new(&dir, &names)
    });
    if let (Some(manage), Some(sessions)) = (&manage, &follow_erase) {
        manage.set_own_stores(construct_agent::erase::own_stores(
            sessions,
            chat.as_ref(),
            manage,
            &activity,
            setup.as_ref(),
            screen.as_ref(),
            look_times.as_ref(),
            screen_texts.as_ref(),
            sent_records.as_ref(),
            suggest.as_ref(),
            matcher.as_ref(),
            rt.handle(),
        ));
    }
    if let (Some(manage), Some(phones)) = (&manage, &phones) {
        let phones = phones.clone();
        manage.set_phone_reset(std::sync::Arc::new(move || {
            phones
                .reset_phones()
                .map_err(|_| "the paired phones could not be told".to_owned())
        }));
    }
    // `memory-erase` asks this loop to stop the host, remove the gear's stores and start it again.
    let (reset_tx, mut reset_rx) =
        tokio::sync::mpsc::unbounded_channel::<std::sync::mpsc::Sender<Result<(), String>>>();
    if let Some(manage) = &manage {
        manage.set_gear_reset(std::sync::Arc::new(move || {
            let (reply_tx, reply_rx) = std::sync::mpsc::channel();
            reset_tx
                .send(reply_tx)
                .map_err(|_| "the agent is stopping".to_owned())?;
            reply_rx
                .recv()
                .map_err(|_| "the agent is stopping".to_owned())?
        }));
    }
    eprintln!(
        "construct-agent {} listening on {}",
        env!("CARGO_PKG_VERSION"),
        server.path().display()
    );
    let server = match &manage {
        Some(manage) => server.with_manage(manage.clone()),
        None => server,
    };
    let (served_tx, mut served_rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let _ = served_tx.send(server.serve());
    });

    // The log readers need no database: they scan on a thread of their own, so neither the
    // first scan nor a slow disk holds up `status`. Dropping the sender asks it to stop.
    let mut follow_alive = Some(spawn_follower(
        &connectors,
        settings.as_ref(),
        observer,
        &activity,
        follow_erase,
    ));

    let result = rt.block_on(async {
        let stop_signal = async {
            let signal = tokio::select! {
                _ = term.recv() => "SIGTERM",
                _ = int.recv() => "SIGINT",
            };
            // First of all: the run uses the host and the database that are stopped next, and it
            // must not add to the queues once they are handed over.
            if let Some(setup) = &setup {
                setup.interrupt();
            }
            if construct_agent::vault::worker_root().is_some() {
                // Stop producing new inputs before handing the queues to the next worker.
                drop(follow_alive.take());
                drop(screen_reads_alive.take());
                construct_agent::vault::worker::checkpoint();
            }
            signal
        };
        tokio::pin!(stop_signal);
        // The start future lives only inside this block, so a signal drops it before
        // the leftover PostgreSQL is stopped. A database that does not start is tried again
        // with growing pauses, so the host and the activity store start once it is up.
        let launch = database::Launch::default();
        let started = {
            let start = database::start_until_up(&paths, &health, &launch, || {
                construct_health.fail(database::reason::NO_DATABASE);
                activity.off(database::reason::NO_DATABASE);
            });
            tokio::pin!(start);
            loop {
                tokio::select! {
                    db = &mut start => break Ok(db),
                    sig = &mut stop_signal => break Err(sig),
                    // An erasure asked for now has no gear to reset; it is told so at once.
                    Some(reply) = reset_rx.recv() => {
                        let _ = reply.send(Err(database::reason::NO_DATABASE.into()));
                    }
                }
            }
        };
        let database = match started {
            Ok(db) => {
                health.set(State::Ready);
                eprintln!("database ready on {}", db.paths().socket_dir.display());
                db
            }
            Err(sig) => {
                eprintln!("{sig} while the database was starting; stopping");
                database::stop_leftover(&paths, &launch).await;
                return Ok(());
            }
        };
        // The activity store is a copy of the records, made in a task of its own: the host does
        // not wait for it and a stop signal cancels it. Without it the agent still runs.
        let activity_task = start_activity(
            &database,
            &activity,
            settings.as_ref().map(|s| (s, &model_state)),
            &link,
        )
        .await;
        // The Construct host needs the database.
        let started = start_construct_until_stopped(
            &database,
            &host_paths,
            (&health, &construct_health),
            settings.as_ref().map(|s| (s, &model_state)),
            &mut stop_signal,
        )
        .await;
        let mut host = match started {
            Ok(host) => host,
            Err(sig) => {
                eprintln!("{sig} while the Construct host was starting; stopped");
                stop_activity(activity_task).await;
                stop_all(None, Some(&database)).await;
                return Ok(());
            }
        };
        if let Some(host) = &host {
            link.set(host.connection().clone());
        }
        let model = settings.as_ref().map(|s| (s, &model_state));
        // A "Delete everything" an earlier start left unfinished is finished at once, on a thread
        // of its own: it asks this loop for the reset below. An erasure the host runs for a wipe
        // is waited out there, for minutes, so it is a thread of the process, not of the runtime,
        // whose stop would wait for it.
        if let Some(manage) = manage.clone() {
            std::thread::spawn(move || manage.heal_leftover_erasure());
        }
        let result = loop {
            let watch = watch_database(&database, &health);
            let watch_host = watch_construct(host.as_mut(), &construct_health);
            let reset = tokio::select! {
                sig = &mut stop_signal => {
                    eprintln!("{sig}: stopping");
                    break Ok(());
                }
                res = &mut served_rx => break match res {
                    Ok(r) => r,
                    Err(_) => Err(std::io::Error::other("the socket server stopped")),
                },
                () = watch => break Ok(()),
                () = watch_host => break Ok(()),
                Some(reply) = reset_rx.recv() => reply,
            };
            let done = reset_construct(
                &mut host,
                &database,
                &host_paths,
                &construct_health,
                model,
                &link,
            )
            .await;
            let _ = reset.send(done);
        };
        stop_activity(activity_task).await;
        stop_all(host, Some(&database)).await;
        result
    });
    // The runtime goes when this function returns, and a setup run that is still on it would panic.
    // The supervisor kills a worker that takes too long, so the wait is short; a run that outlasts
    // it is kept for the next worker all the same.
    if let Some(setup) = &setup {
        setup.interrupt();
        if !setup.wait_ended(std::time::Duration::from_secs(2)) {
            eprintln!("the dashboard setup was still running when the agent stopped");
        }
    }
    drop(follow_alive);
    drop(screen_alive);
    drop(looks_alive);
    drop(screen_reads_alive);
    drop(records_alive);
    result
}

/// What `status` reports as `service`. The platform's service handle is built once, here:
/// building it can start a program (macOS asks `id` for the user), and `status` must not. Where
/// it cannot be built (no home directory, `id` fails) the check answers `None`, so the reply
/// has no `service` and the app shows it as unknown.
#[cfg(unix)]
fn login_service() -> impl Fn() -> Option<bool> + Send + Sync + 'static {
    let login = construct_agent::autostart::current()
        .inspect_err(|e| eprintln!("construct-agent: start at login cannot be checked: {e}"))
        .ok();
    move || login.as_ref().map(|login| login.is_installed())
}

/// The settings file. A file that cannot be read must not stop the agent: then `settings-*`
/// answer an error and no log reader starts.
#[cfg(unix)]
fn open_settings() -> Option<construct_agent::settings::Settings> {
    use construct_agent::settings;

    match settings::config_dir().and_then(|dir| settings::Settings::open(&dir)) {
        Ok(s) => Some(s),
        Err(e) => {
            eprintln!("settings unavailable: {e}");
            None
        }
    }
}

/// The phone service: it listens only when a phone is paired or a pairing is open. When it cannot
/// start (the phones' file is unreadable, or the port of the paired phones is taken), the phone
/// commands answer an error and the rest of the agent runs.
#[cfg(unix)]
fn open_phones(rt: &tokio::runtime::Runtime) -> Option<construct_agent::phone::Service> {
    use construct_agent::phone::{DEFAULT_PORT, Service};

    let started = match construct_agent::settings::config_dir() {
        Ok(dir) => rt
            .block_on(Service::start(
                dir,
                ([0, 0, 0, 0], DEFAULT_PORT).into(),
                None,
            ))
            .map_err(|e| e.to_string()),
        Err(e) => Err(e.to_string()),
    };
    match started {
        Ok(phones) => Some(phones),
        Err(e) => {
            eprintln!("phones unavailable: {e}");
            None
        }
    }
}

/// Writes the default activity dashboard into the workspace when there is none, writes the guide
/// files for the chat, reads the document and keeps reading it when it changes. A failure is only
/// logged: the dashboard is a document the app can do without, and the guide files are text the
/// dashboard can do without too.
#[cfg(unix)]
fn open_dashboard(
    settings: Option<construct_agent::settings::Settings>,
) -> Option<construct_agent::dashboard_document::Dashboard> {
    use construct_agent::{
        dashboard, dashboard_document::Dashboard, dashboard_guide, records, workspace::Workspace,
    };

    let opened = records::data_dir()
        .map_err(construct_agent::workspace::Error::from)
        .and_then(|dir| Workspace::open(&dir))
        .and_then(|workspace| {
            let screen = settings
                .as_ref()
                .is_some_and(|settings| settings.collects(construct_agent::screen::SOURCE));
            let written = dashboard::ensure_default_for(&workspace, screen)?;
            Ok((workspace, written))
        });
    match opened {
        Ok((workspace, written)) => {
            if written {
                eprintln!("the default activity dashboard written");
            }
            if let Err(e) = dashboard_guide::write(&workspace) {
                eprintln!("the dashboard guide files are not written: {e}");
            }
            if let Err(e) = construct_agent::activity::common::write(&workspace) {
                eprintln!("the list of activities is not written: {e}");
            }
            let switch = settings.map(
                |settings| -> construct_agent::dashboard_document::ScreenSwitch {
                    std::sync::Arc::new(move || settings.collects(construct_agent::screen::SOURCE))
                },
            );
            let dashboard = Dashboard::open_with(std::sync::Arc::new(workspace), switch);
            dashboard.watch();
            Some(dashboard)
        }
        Err(e) => {
            eprintln!("the dashboard is not available: {e}");
            None
        }
    }
}

/// Serve the chat commands; without settings (the model comes from them) or without a data
/// directory they answer an error. The chat is returned too, for the person's erasure.
#[cfg(unix)]
// One argument for each part the chat is built over; a struct would only move the list.
#[allow(clippy::too_many_arguments)]
fn with_chat(
    server: construct_agent::ipc::Server,
    settings: Option<&construct_agent::settings::Settings>,
    handle: &tokio::runtime::Handle,
    link: &construct_agent::chat::Link,
    manage: Option<&construct_agent::manage::Manager>,
    observer: Option<construct_agent::follow::Observer>,
    activity: &construct_agent::activity::Feed,
    render_tool: Option<std::sync::Arc<dyn construct_agent::chat::tool::ChatTool>>,
    os_tools: Vec<std::sync::Arc<dyn construct_agent::chat::tool::ChatTool>>,
    access: &construct_agent::ipc::ToolAccess,
    model_state: &construct_agent::model::ModelState,
    scan: &construct_agent::follow::Stats,
) -> (
    construct_agent::ipc::Server,
    Option<construct_agent::chat::Chat>,
    Option<construct_agent::dashboard_setup::SetupJob>,
) {
    use construct_agent::chat::{Chat, Deadlines};
    let Some(settings) = settings else {
        return (server, None, None);
    };
    // The chat on Claude Code has the agent's tools (the Time tracker, the other apps) through this
    // binary as an MCP server, which asks the agent: it has the server where there is a tool.
    let listed: Vec<String> = render_tool
        .iter()
        .chain(&os_tools)
        .map(|tool| tool.name().to_owned())
        .collect();
    let claude_app = (!listed.is_empty())
        .then(|| agent_exe().ok())
        .flatten()
        .map(|exe| {
            construct_agent::claude_chat::AppServer::of_this_agent(exe)
                .with_token(access.token())
                .with_listed(listed)
        });
    let chat = construct_agent::records::data_dir()
        .map_err(|e| e.to_string())
        .and_then(|dir| {
            Chat::new(settings.clone(), &dir, handle.clone(), Deadlines::default())
                .map(|chat| {
                    let collecting = settings.clone();
                    chat.with_link(link.clone()).with_recorder(
                        activity.recorder_while(move || {
                            collecting.collects(construct_agent::chat::SOURCE)
                        }),
                    )
                })
                .map(|chat| {
                    let workspace = dir.join(construct_agent::workspace::DIR_NAME);
                    chat.with_claude_setup(construct_agent::claude_setup::ClaudeSetup::new(
                        workspace.clone(),
                    ))
                    .with_claude_code(workspace, claude_app)
                })
                .map(|chat| {
                    let pm = activity.urgent().map_or_else(Vec::new, |urgent| {
                        construct_agent::chat::pm::tools(
                            &dir,
                            activity,
                            &urgent,
                            construct_agent::chat::pm::sessions_of(activity, handle),
                        )
                    });
                    with_file_tools(
                        chat,
                        &dir,
                        render_tool,
                        pm.into_iter().chain(os_tools).collect(),
                    )
                })
                .map(|chat| match observer {
                    Some(observer) => chat.with_observer(observer),
                    None => chat,
                })
                .map(|chat| (chat, dir))
                .map_err(|e| e.to_string())
        });
    match chat {
        Ok((chat, dir)) => {
            let (server, setup) = with_setup_job(
                server.with_chat(chat.clone()),
                &chat,
                &dir,
                settings,
                manage,
                activity,
                model_state,
                scan,
            );
            (server, Some(chat), setup)
        }
        Err(e) => {
            eprintln!("chat unavailable: {e}");
            (server, None, None)
        }
    }
}

/// Serve the setup of the dashboard as a background job that runs on `chat`. Without the
/// workspace folder it answers an error.
#[cfg(unix)]
// One argument for each part the job is built over; a struct would only move the list.
#[allow(clippy::too_many_arguments)]
fn with_setup_job(
    server: construct_agent::ipc::Server,
    chat: &construct_agent::chat::Chat,
    dir: &std::path::Path,
    settings: &construct_agent::settings::Settings,
    manage: Option<&construct_agent::manage::Manager>,
    activity: &construct_agent::activity::Feed,
    model_state: &construct_agent::model::ModelState,
    scan: &construct_agent::follow::Stats,
) -> (
    construct_agent::ipc::Server,
    Option<construct_agent::dashboard_setup::SetupJob>,
) {
    use construct_agent::dashboard_setup::SetupJob;
    let workspace = match construct_agent::workspace::Workspace::open(dir) {
        Ok(workspace) => std::sync::Arc::new(workspace),
        Err(e) => {
            eprintln!("the dashboard setup is not available: {e}");
            return (server, None);
        }
    };
    let job =
        SetupJob::open(settings.clone(), chat.clone(), workspace, dir).with_feed(activity.clone());
    // The first read of the session files may still go on when the person starts the setup.
    let job = job
        .with_scan(scan.clone())
        .with_model_state(model_state.clone());
    let job = match manage {
        Some(manage) => job.with_facts(manage.clone()),
        None => job,
    };
    // The sessions are read for notes by the person's own model, or by their Claude Code.
    let gateway = |flow| construct_agent::activity::label::gateway(settings, model_state, flow);
    let job = match gateway(construct_agent::model::Flow::SessionNotes) {
        Some(gateway) => job.with_notes(std::sync::Arc::new(gateway)),
        None => job,
    };
    // Their notes are made into the profile by a model of its own.
    let job = match gateway(construct_agent::model::Flow::Profile) {
        Some(gateway) => job.with_profile(std::sync::Arc::new(gateway)),
        None => job,
    };
    let job = match construct_agent::rules_files::Roots::from_env() {
        Some(roots) => job.with_rules(roots),
        None => job,
    };
    // A lock of the memory replaces this worker: the run that went in the old one starts again.
    if job.resume() {
        eprintln!("the dashboard setup was started again after the agent stopped");
    }
    (server.with_setup(job.clone()), Some(job))
}

/// `chat` with the file tools over the workspace folder in `dir`, the dashboard tool when there is
/// one, and the sub-agent tool after them.
/// Without the folder the chat has
/// no tools, and the reason (never a path) is logged. A tool file that does not fit the tools stops
/// the start.
#[cfg(unix)]
fn with_file_tools(
    chat: construct_agent::chat::Chat,
    dir: &std::path::Path,
    render_tool: Option<std::sync::Arc<dyn construct_agent::chat::tool::ChatTool>>,
    more_tools: Vec<std::sync::Arc<dyn construct_agent::chat::tool::ChatTool>>,
) -> construct_agent::chat::Chat {
    use construct_agent::chat::tool::{chat_list, setup_list};
    let workspace = match construct_agent::workspace::Workspace::open(dir) {
        Ok(workspace) => std::sync::Arc::new(workspace),
        Err(e) => {
            eprintln!("workspace unavailable: {e}");
            return chat;
        }
    };
    // The names, texts and order of the tools are in the tool file, read here once; the PM's tools
    // (`chat::pm`) and the tools for the other apps (`ax_tools`) carry their own and follow them.
    let render = render_tool.is_some();
    let setup = setup_list(
        construct_agent::chat::tool::setup_tools(&workspace, render_tool.clone()),
        render,
    );
    let chat = match setup {
        Ok(tools) => chat.with_setup_tools(tools),
        Err(e) => tool_file_refused(&e),
    };
    match chat_list(
        construct_agent::chat::tool::standard_tools(&workspace, render_tool),
        render,
    )
    .and_then(|tools| tools.extended(more_tools).map_err(|e| e.to_string()))
    {
        Ok(tools) => chat.with_tools(tools),
        Err(e) => tool_file_refused(&e),
    }
}

/// The agent does not start with a tool file that does not fit its tools: that is a broken build,
/// not a state a person can mend, and a chat with no tools would look like one that works.
#[cfg(unix)]
fn tool_file_refused(reason: &str) -> ! {
    eprintln!("the tool file cannot be used: {reason}");
    std::process::exit(1)
}

/// Serve the settings commands from `settings`; without them they answer an error.
#[cfg(unix)]
fn with_settings(
    server: construct_agent::ipc::Server,
    settings: Option<&construct_agent::settings::Settings>,
) -> construct_agent::ipc::Server {
    match settings {
        Some(s) => server.with_settings(s.clone()),
        None => server,
    }
}

/// The sender of prompts to Construct, started on a thread of its own. Without settings (the model
/// comes from them) or a data directory there is none, and `backfill` answers an error.
#[cfg(unix)]
fn open_manage(
    settings: Option<&construct_agent::settings::Settings>,
    link: &construct_agent::chat::Link,
    model_state: &construct_agent::model::ModelState,
) -> Option<construct_agent::manage::Manager> {
    let settings = settings?;
    let opened = construct_agent::records::data_dir().and_then(|dir| {
        construct_agent::manage::Manager::open(&dir, settings.clone(), link.clone())
    });
    match opened {
        Ok(manage) => {
            manage.set_spend(model_state.spend().clone());
            manage.spawn();
            Some(manage)
        }
        Err(e) => {
            eprintln!("sending prompts to construct unavailable: {e}");
            None
        }
    }
}

/// The suggester over the agent's data directory, answered by the person's model or Claude Code;
/// its passes run on `handle`. `None` without settings, a data directory or a gateway.
#[cfg(unix)]
fn open_suggest(
    settings: Option<&construct_agent::settings::Settings>,
    model: &construct_agent::model::ModelState,
    handle: &tokio::runtime::Handle,
) -> Option<construct_agent::suggest::Suggester> {
    let settings = settings?;
    let dir = construct_agent::records::data_dir().ok()?;
    let gateway = construct_agent::activity::label::gateway(
        settings,
        model,
        construct_agent::model::Flow::Suggestions,
    )?;
    let suggest = construct_agent::suggest::Suggester::new(
        construct_agent::suggest::store::Suggestions::open(&dir),
        settings.clone(),
        std::sync::Arc::new(gateway),
        construct_agent::suggest::Config::from_env(),
    );
    suggest.set_runner(construct_agent::suggest::Runner {
        handle: handle.clone(),
        agent: std::sync::Arc::new(construct_agent::suggest::run::ClaudeCode::new(
            construct_agent::claude_code::Search::from_env(),
        )),
        data_dir: dir.clone(),
        claude_dir: construct_agent::rules_files::Roots::from_env().map(|r| r.claude),
        generic_folder: std::env::home_dir(),
    });
    suggest.set_spend(model.spend().clone());
    handle.spawn(suggest.clone().run());
    Some(suggest)
}

/// One observer of the new user turns that tells each of the two, when it is there.
#[cfg(unix)]
fn combined_observer(
    manage: Option<&construct_agent::manage::Manager>,
    suggest: Option<&construct_agent::suggest::Suggester>,
) -> Option<construct_agent::follow::Observer> {
    let observers: Vec<construct_agent::follow::Observer> = manage
        .map(construct_agent::manage::Manager::observer)
        .into_iter()
        .chain(suggest.map(construct_agent::suggest::Suggester::observer))
        .collect();
    construct_agent::follow::combine(observers)
}

/// Starts the follower of the session files of every known tool, on the agent's data directory.
/// New user prompts go to `manage`.
#[cfg(unix)]
fn spawn_follower(
    stats: &construct_agent::follow::Stats,
    settings: Option<&construct_agent::settings::Settings>,
    observer: Option<construct_agent::follow::Observer>,
    activity: &construct_agent::activity::Feed,
    erase: Option<construct_agent::follow::Erase>,
) -> std::sync::mpsc::Sender<()> {
    let tools =
        construct_agent::follow::tools(construct_agent::records::data_dir().ok().as_deref());
    let Some(settings) = settings else {
        // Without the user's switches nothing is collected: no reader starts.
        for name in construct_agent::follow::source_names(&tools) {
            stats.not_started(name, "not started: settings unavailable");
        }
        return std::sync::mpsc::channel().0;
    };
    let paths = construct_agent::ipc::absolute_env_path("HOME")
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "HOME is not set"))
        .and_then(|home| Ok((home, construct_agent::records::data_dir()?)));
    let snapshots = match &paths {
        Ok((_, data)) => construct_agent::follow::snapshots(data),
        // The follower tells the tools why; the sources it is given none of.
        Err(e) => {
            for name in construct_agent::follow::SNAPSHOT_SOURCES {
                stats.not_started(name, &format!("not started: {e}"));
            }
            Vec::new()
        }
    };
    construct_agent::follow::spawn_observed(
        tools,
        snapshots,
        paths,
        stats,
        Some(construct_agent::follow::Gate::of(settings)),
        observer,
        Some(activity.recorder()),
        erase,
    )
}

/// [`start_construct`] until it ends, or until `stop_signal` fires (`Err` with the signal's
/// name) or PostgreSQL stops answering (no host). In both cases the host that was begun is
/// stopped, and awaited, before this returns, so the caller may stop the database at once.
#[cfg(unix)]
async fn start_construct_until_stopped<S>(
    db: &construct_agent::database::Database,
    paths: &construct_agent::host::Paths,
    (health, construct_health): (
        &construct_agent::database::Health,
        &construct_agent::database::Health,
    ),
    model: Option<(
        &construct_agent::settings::Settings,
        &construct_agent::model::ModelState,
    )>,
    stop_signal: &mut S,
) -> Result<Option<construct_agent::host::Host>, &'static str>
where
    S: std::future::Future<Output = &'static str> + Unpin,
{
    use construct_agent::database::{State, reason};

    construct_health.set(State::Starting);
    let abort = tokio_util::sync::CancellationToken::new();
    let start = start_construct(db, paths, construct_health, model, &abort);
    tokio::pin!(start);
    tokio::select! {
        host = &mut start => Ok(host),
        sig = stop_signal => {
            abort.cancel();
            stop_all(start.await, None).await;
            Err(sig)
        }
        // `watch_database` reports it; do not wait for the host's own timeout.
        () = watch_database(db, health) => {
            abort.cancel();
            stop_all(start.await, None).await;
            construct_health.fail(reason::NO_DATABASE);
            Ok(None)
        }
    }
}

/// Create the graph storage database and start the Construct host on it, and record the
/// outcome in `health`; a host that fails to start leaves the agent running without it.
#[cfg(unix)]
async fn start_construct(
    db: &construct_agent::database::Database,
    paths: &construct_agent::host::Paths,
    health: &construct_agent::database::Health,
    model: Option<(
        &construct_agent::settings::Settings,
        &construct_agent::model::ModelState,
    )>,
    abort: &tokio_util::sync::CancellationToken,
) -> Option<construct_agent::host::Host> {
    use construct_agent::database::{State, reason};
    use construct_agent::host::{GRAPH_DBNAME, Host};

    if let Err(e) = db.ensure_database(GRAPH_DBNAME).await {
        health.fail(reason::GRAPH_DATABASE);
        eprintln!("construct failed: {e}");
        return None;
    }
    match Host::start(paths, db.paths(), model, abort).await {
        Ok(host) => {
            health.set(State::Ready);
            eprintln!("construct ready on 127.0.0.1:{}", host.connection().port);
            Some(host)
        }
        Err(e) => {
            health.fail(reason::GEAR_START);
            eprintln!("construct failed: {e:#}");
            None
        }
    }
}

/// Stops the Construct host, removes the gear's stores of the person (its own tables and the
/// graph database) and starts the host again, empty. The callers have switched collection off,
/// so nothing writes meanwhile. An error is a fixed plain reason; the host is then not running.
#[cfg(unix)]
async fn reset_construct(
    host: &mut Option<construct_agent::host::Host>,
    db: &construct_agent::database::Database,
    paths: &construct_agent::host::Paths,
    health: &construct_agent::database::Health,
    model: Option<(
        &construct_agent::settings::Settings,
        &construct_agent::model::ModelState,
    )>,
    link: &construct_agent::chat::Link,
) -> Result<(), String> {
    use construct_agent::database::State;
    use construct_agent::host::GRAPH_DBNAME;

    link.clear();
    if let Some(old) = host.take()
        && let Err(e) = old.stop().await
    {
        eprintln!("construct: {e:#}");
    }
    health.set(State::Starting);
    if let Err(e) = paths.erase_gear_files() {
        health.fail(construct_agent::database::reason::GEAR_START);
        eprintln!("construct: the gear's files were not removed: {e}");
        return Err("the gear's files could not be removed".into());
    }
    if let Err(e) = db.reset_database(GRAPH_DBNAME).await {
        health.fail(construct_agent::database::reason::GRAPH_DATABASE);
        eprintln!("construct: {e}");
        return Err("the graph database could not be emptied".into());
    }
    let abort = tokio_util::sync::CancellationToken::new();
    match start_construct(db, paths, health, model, &abort).await {
        Some(started) => {
            link.set(started.connection().clone());
            *host = Some(started);
            Ok(())
        }
        None => Err("the Construct host did not start again".into()),
    }
}

/// Make the activity database, then open the store in a task of its own, build it from the
/// record files and keep it up to date with what `feed` is given. A failure is only logged and
/// shown in `status`: the store is a copy and the agent does not need it.
#[cfg(unix)]
async fn start_activity(
    db: &construct_agent::database::Database,
    feed: &construct_agent::activity::Feed,
    model: Option<(
        &construct_agent::settings::Settings,
        &construct_agent::model::ModelState,
    )>,
    link: &construct_agent::chat::Link,
) -> Option<tokio::task::JoinHandle<()>> {
    use construct_agent::activity::{DBNAME, Store};
    use construct_agent::records::{self, FileSink};

    if let Err(e) = db.ensure_database(DBNAME).await {
        eprintln!("activity store off: {e}");
        feed.off(&e.to_string());
        return None;
    }
    let socket_dir = db.paths().socket_dir.clone();
    let feed = feed.clone();
    let model = model.map(|(settings, state)| (settings.clone(), state.clone()));
    let link = link.clone();
    Some(tokio::spawn(async move {
        let opened = async {
            let store = Store::open(&socket_dir).await.map_err(|e| e.to_string())?;
            let data_dir = records::data_dir().map_err(|e| e.to_string())?;
            Ok::<_, String>((store, FileSink::new(&data_dir)))
        };
        match opened.await {
            Ok((store, files)) => {
                if let Ok(workspace) = records::data_dir()
                    .map_err(construct_agent::workspace::Error::from)
                    .and_then(|dir| construct_agent::workspace::Workspace::open(&dir))
                {
                    let workspace = std::sync::Arc::new(workspace);
                    feed.watch_findings(workspace.clone());
                    // The agent labels the sessions itself; it ends with the feed.
                    let labeller = model.as_ref().and_then(|(settings, state)| {
                        let gateway = construct_agent::activity::label::gateway(
                            settings,
                            state,
                            construct_agent::model::Flow::Labeller,
                        )?;
                        let data = records::data_dir().ok()?;
                        Some(
                            construct_agent::activity::label::Labeller::new(
                                workspace,
                                FileSink::new(&data),
                                settings.clone(),
                                std::sync::Arc::new(gateway),
                            )
                            .with_spend(state.spend().clone())
                            .with_feed(feed.clone())
                            .with_profile(std::sync::Arc::new(
                                construct_agent::activity::label::HostProfile::new(link),
                            )),
                        )
                    });
                    tokio::select! {
                        () = feed.run(&store, &files) => {}
                        () = async {
                            match labeller {
                                Some(labeller) => labeller.run().await,
                                None => std::future::pending().await,
                            }
                        } => {}
                    }
                    return;
                }
                feed.run(&store, &files).await;
            }
            Err(e) => {
                eprintln!("activity store off: {e}");
                feed.off(&e);
            }
        }
    }))
}

/// Cancel the activity task when it still runs, before PostgreSQL is stopped. What the dropped
/// pool leaves open is closed by PostgreSQL's fast shutdown, which ends every session; a rebuild
/// that was cut off is rolled back.
#[cfg(unix)]
async fn stop_activity(task: Option<tokio::task::JoinHandle<()>>) {
    if let Some(task) = task {
        task.abort();
        if let Err(e) = task.await
            && e.is_panic()
        {
            eprintln!("activity store off: its task panicked");
        }
    }
}

/// Resolves never; marks the database failed when PostgreSQL stops answering. The agent
/// itself keeps running.
#[cfg(unix)]
async fn watch_database(
    db: &construct_agent::database::Database,
    health: &construct_agent::database::Health,
) {
    use construct_agent::database::reason;
    db.watch().await;
    health.fail(reason::STOPPED_ANSWERING);
    eprintln!("database failed: PostgreSQL stopped answering");
    std::future::pending::<()>().await;
}

/// The same for a Construct host that stops on its own.
#[cfg(unix)]
async fn watch_construct(
    host: Option<&mut construct_agent::host::Host>,
    health: &construct_agent::database::Health,
) {
    use construct_agent::database::reason;
    if let Some(host) = host {
        let res = host.stopped().await;
        health.fail(reason::GEAR_STOPPED);
        match res {
            Ok(()) => eprintln!("construct failed: the host stopped"),
            Err(e) => eprintln!("construct failed: {e:#}"),
        }
    }
    std::future::pending::<()>().await;
}

/// Stop the Construct host first, since it uses the database, then the database.
#[cfg(unix)]
async fn stop_all(
    host: Option<construct_agent::host::Host>,
    database: Option<&construct_agent::database::Database>,
) {
    if let Some(host) = host
        && let Err(e) = host.stop().await
    {
        eprintln!("construct: {e:#}");
    }
    if let Some(db) = database
        && let Err(e) = db.stop().await
    {
        eprintln!("{e}");
    }
}

#[cfg(not(unix))]
fn run() -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "the agent socket is not implemented on this platform yet",
    ))
}

/// Print the agent's status line and exit 0 when it reports `running`; print
/// `stopped` with the reason and exit 1 otherwise.
#[cfg(unix)]
fn status() -> ExitCode {
    let reply = construct_agent::ipc::socket_path()
        .and_then(|p| {
            let reply = construct_agent::ipc::query_status(&p);
            #[cfg(target_os = "macos")]
            let reply = reply
                .or_else(|_| construct_agent::ipc::query_status(&p.with_file_name("vault.sock")));
            reply
        })
        .and_then(|line| running_reply(&line));
    match reply {
        Ok(line) => {
            println!("{line}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            println!("{}", stopped(&e.to_string()));
            ExitCode::FAILURE
        }
    }
}

/// `memory-check`: ask the running agent to run the committed memory cases on the connected model,
/// and print each line of its answer as it comes. The exit code is 0 only for a "good enough"
/// verdict.
#[cfg(unix)]
fn memory_check() -> ExitCode {
    // A case takes minutes before its line comes.
    let wait = std::time::Duration::from_mins(30);
    let mut verdict = false;
    let streamed = construct_agent::ipc::socket_path().and_then(|path| {
        construct_agent::ipc::request_stream(&path, "memory-check", wait, |line| {
            println!("{line}");
            verdict |= serde_json::from_str::<serde_json::Value>(line)
                .is_ok_and(|v| v["result"] == construct_agent::memory_check::GOOD);
        })
    });
    match streamed {
        Ok(()) if verdict => ExitCode::SUCCESS,
        Ok(()) => ExitCode::FAILURE,
        Err(e) => {
            println!("{}", stopped(&e.to_string()));
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(unix))]
fn memory_check() -> ExitCode {
    println!("{}", stopped("unsupported platform"));
    ExitCode::FAILURE
}

/// `backfill [--days N] [--limit N] [--dry-run]`: ask the running agent to send the prompts it has
/// already collected. A dry run only counts them. The answer line is printed; the exit code is 1
/// when it is an error.
#[cfg(unix)]
fn backfill(args: &[String]) -> ExitCode {
    let request = match backfill_request(args) {
        Ok(request) => request,
        Err(e) => {
            eprintln!("error: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    // Counting the history reads every record file, which takes a while on a big one.
    let reply = construct_agent::ipc::socket_path().and_then(|path| {
        construct_agent::ipc::request(
            &path,
            &format!("backfill {request}"),
            std::time::Duration::from_secs(300),
        )
    });
    match reply {
        Ok(line) => {
            println!("{line}");
            let failed = serde_json::from_str::<serde_json::Value>(&line)
                .map_or(true, |v| v.get("error").is_some());
            if failed {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(e) => {
            eprintln!("error: the agent did not answer: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `mcp`: the MCP server of what the person has in the app on stdin and stdout, each tool call
/// read commands of the running agent. `mcp --chat` is the server of the app's own chat on Claude
/// Code.
#[cfg(unix)]
fn mcp(args: &[String]) -> ExitCode {
    use construct_agent::mcp::Set;
    let set = match args {
        [] => Set::Person,
        [flag] if flag == "--chat" => Set::Chat,
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    // The server of the chat is started with the token the agent wants in each of its commands.
    let token = (set == Set::Chat)
        .then(|| std::env::var(construct_agent::mcp::TOKEN_VAR).unwrap_or_default());
    // Bind an external MCP conversation to one worker. A later unlock
    // must not silently restore access to a client from the last session.
    #[cfg(target_os = "macos")]
    let bound = std::sync::OnceLock::<std::path::PathBuf>::new();
    let ask = |line: &str| {
        let line = match &token {
            Some(token) => construct_agent::mcp::with_token(line, token),
            None => line.to_owned(),
        };
        construct_agent::ipc::socket_path()
            .and_then(|path| {
                #[cfg(target_os = "macos")]
                let path = {
                    let target = std::fs::read_link(&path).or_else(|_| path.canonicalize())?;
                    bound.get_or_init(|| target).clone()
                };
                construct_agent::ipc::request_all(&path, &line, std::time::Duration::from_secs(30))
            })
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused => {
                    "Construct is not running on this computer: open the Construct app".to_owned()
                }
                _ => format!("Construct did not answer: {e}"),
            })
    };
    match construct_agent::mcp::serve(
        std::io::stdin().lock(),
        std::io::stdout().lock(),
        set,
        &ask,
        &construct_agent::chat::dashboard_view::Calendar::default(),
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(unix))]
fn mcp(_: &[String]) -> ExitCode {
    eprintln!("error: unsupported platform");
    ExitCode::FAILURE
}

#[cfg(not(unix))]
fn backfill(_: &[String]) -> ExitCode {
    eprintln!("error: unsupported platform");
    ExitCode::FAILURE
}

/// The JSON of the `backfill` command from its command-line flags.
#[cfg(unix)]
fn backfill_request(args: &[String]) -> Result<String, String> {
    let mut request = serde_json::Map::new();
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--dry-run" => {
                request.insert("dry_run".into(), true.into());
            }
            "--days" | "--limit" => {
                let value = args
                    .next()
                    .ok_or_else(|| format!("{flag} needs a number"))?;
                let number: u32 = value
                    .parse()
                    .map_err(|_| format!("{flag} needs a whole number, not {value}"))?;
                request.insert(flag.trim_start_matches("--").into(), number.into());
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(serde_json::Value::Object(request).to_string())
}

#[cfg(not(unix))]
fn status() -> ExitCode {
    println!("{}", stopped("unsupported platform"));
    ExitCode::FAILURE
}

/// The reply line itself when it is JSON saying `"status":"running"`.
#[cfg(unix)]
fn running_reply(line: &str) -> std::io::Result<String> {
    let value: serde_json::Value = serde_json::from_str(line).map_err(|e| {
        std::io::Error::new(std::io::ErrorKind::InvalidData, format!("bad reply: {e}"))
    })?;
    if value["status"] == "running" {
        Ok(line.to_string())
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "the agent did not report running",
        ))
    }
}

fn stopped(reason: &str) -> String {
    serde_json::json!({ "status": "stopped", "reason": reason }).to_string()
}
