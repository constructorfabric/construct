//! Construct agent: an own program that keeps running after the app
//! window is closed. It answers a `status` call on a user-only Unix socket.

#[cfg(unix)]
pub mod activity;
#[cfg(unix)]
pub mod allowed;
pub mod autostart;
#[cfg(unix)]
pub mod ax_tools;
#[cfg(unix)]
pub mod browser_endpoint;
#[cfg(unix)]
pub mod browser_tabs;
#[cfg(unix)]
pub mod chat;
#[cfg(unix)]
pub mod chat_match;
#[cfg(unix)]
pub mod claude_app_mcp;
#[cfg(unix)]
pub mod claude_chat;
#[cfg(unix)]
pub mod claude_code;
#[cfg(unix)]
pub mod claude_mcp;
#[cfg(unix)]
pub mod claude_model;
#[cfg(unix)]
pub mod claude_setup;
#[cfg(unix)]
pub mod claude_stream;
#[cfg(unix)]
pub mod codex_mcp;
#[cfg(unix)]
pub mod dashboard;
#[cfg(unix)]
pub mod dashboard_details;
#[cfg(unix)]
pub mod dashboard_document;
#[cfg(unix)]
pub mod dashboard_guide;
#[cfg(unix)]
pub mod dashboard_numbers;
pub mod dashboard_projects;
#[cfg(unix)]
pub mod dashboard_screen;
#[cfg(unix)]
pub mod dashboard_setup;
#[cfg(unix)]
pub mod database;
#[cfg(unix)]
mod diagnostics;
pub mod erase;
pub mod follow;
#[cfg(unix)]
pub mod forget;
#[cfg(unix)]
pub mod host;
pub mod ipc;
#[cfg(unix)]
pub mod looks;
#[cfg(target_os = "macos")]
pub mod mac_ax;
#[cfg(target_os = "macos")]
pub mod mac_screenshot;
#[cfg(target_os = "macos")]
pub mod mac_signals;
#[cfg(target_os = "macos")]
pub mod mac_window_text;
#[cfg(unix)]
pub mod manage;
#[cfg(unix)]
pub mod mcp;
#[cfg(unix)]
pub mod mcp_app;
#[cfg(unix)]
pub mod memory_check;
#[cfg(unix)]
pub mod memory_match;
#[cfg(unix)]
pub mod memory_tools;
#[cfg(unix)]
pub mod model;
#[cfg(unix)]
pub mod model_test;
#[cfg(unix)]
pub mod pattern_calls;
#[cfg(unix)]
pub mod pgvector;
#[cfg(unix)]
pub mod phone;
#[cfg(unix)]
pub mod profile_build;
#[cfg(unix)]
pub mod recommendation_cards;
#[cfg(unix)]
pub mod recommendations;
pub mod records;
#[cfg(unix)]
pub mod resume;
#[cfg(unix)]
pub mod rules_files;
#[cfg(unix)]
pub mod screen;
#[cfg(unix)]
pub mod screen_reads;
#[cfg(unix)]
pub mod screen_records;
pub mod screen_text;
#[cfg(unix)]
pub mod screenshots;
#[cfg(unix)]
pub mod sent_records;
#[cfg(unix)]
pub mod session_files;
#[cfg(unix)]
pub mod session_guesses;
#[cfg(unix)]
pub mod session_notes;
#[cfg(unix)]
pub mod settings;
#[cfg(unix)]
pub mod spend;
#[cfg(unix)]
pub mod suggest;
mod sync;
pub mod window_walk;
#[cfg(unix)]
pub mod workspace;

pub mod vault;
