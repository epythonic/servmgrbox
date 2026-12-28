#![deny(unsafe_code)]

mod account_failure;
mod accounts;
mod agent_login;
mod app_error;
#[cfg(target_os = "macos")]
mod app_menu;
mod app_state;
mod authorized_keys;
mod cleanup;
mod cleanup_failure;
mod command_failure;
mod command_guard;
mod commands;
mod compose;
mod compose_failure;
mod compose_target;
mod container_failure;
mod container_items;
mod container_runtime;
mod container_usage;
mod containers;
mod crash;
mod credential_failure;
mod credentials;
mod cron_failure;
mod cron_jobs;
mod cron_schedule;
mod dial;
mod disk;
mod file_browser;
mod file_editor;
mod file_failure;
mod file_systems;
mod file_transfer;
mod firewall;
mod firewall_failure;
mod host_name;
mod inventory;
mod journal_access;
mod kernel_address;
mod key_failure;
mod key_login;
mod key_login_failure;
mod known_hosts;
mod local_path;
mod log_failure;
mod log_stream;
mod logs;
mod long_session;
mod memory_load;
mod migrations;
mod models;
mod overview;
mod package_failure;
mod package_manager;
mod package_upgrades;
mod packages;
mod power;
mod power_failure;
mod private_keys;
mod problems;
mod process_failure;
mod process_group;
mod processes;
#[cfg(target_os = "macos")]
mod quit_request;
mod reboot_need;
mod remote_write;
mod saved_commands;
mod script_output;
mod sealed_file;
mod security;
mod security_failure;
mod server_call;
mod server_failure;
mod server_files;
mod server_list_failure;
mod server_list_file;
mod server_path;
mod server_summaries;
mod servers;
mod services;
mod socket_items;
mod sockets;
mod ssh;
mod ssh_agent;
mod ssh_config;
mod ssh_config_check;
mod storage;
mod sudo;
mod terminal;
mod terminal_failure;
mod tunnel_failure;
mod tunnels;
mod unit_list;
mod utf8_stream;
mod watch_pulse;
mod wildcard;
mod window_place;
mod workspace;

pub(crate) use app_error::AppError;

use app_state::{AppState, StartupStatus};
use tauri::{App, Emitter, Manager};

/// Открывает окно приложения и работает, пока оно не закрыто.
#[expect(
    clippy::too_many_lines,
    reason = "the list of the commands: one line each, and Tauri takes it only whole"
)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .setup(|app| Ok(prepare(app)?))
        .on_window_event(|_window, _event| {
            #[cfg(target_os = "macos")]
            if matches!(_event, tauri::WindowEvent::Destroyed) {
                quit_request::answer(true);
            }
        })
        .invoke_handler(command_guard::guarded(tauri::generate_handler![
            commands::app::get_startup_error,
            commands::app::get_workspace,
            commands::app::save_workspace,
            commands::app::get_settings,
            commands::app::save_settings,
            commands::app::note_quit_question,
            commands::app::refuse_quit,
            commands::app::set_quit_label,
            commands::credentials::get_credential_status,
            commands::credentials::unlock_credentials,
            commands::credentials::lock_credentials,
            commands::credentials::note_use,
            commands::credentials::change_master_password,
            commands::credentials::reset_credentials,
            commands::servers::list_servers,
            commands::servers::read_ssh_sources,
            commands::servers::inspect_private_key,
            commands::servers::list_agent_keys,
            commands::servers::get_saved_secrets,
            commands::servers::get_server_change_effect,
            commands::servers::get_server_delete_effect,
            commands::servers::save_server,
            commands::servers::delete_server,
            commands::servers::export_server_list,
            commands::servers::check_server_list,
            commands::servers::preview_server_list,
            commands::servers::import_server_list,
            commands::connection::connect_server,
            commands::connection::replace_host_key,
            commands::connection::accept_host_key,
            commands::connection::cancel_operation,
            commands::connection::disconnect_server,
            commands::overview::read_problem_signals,
            commands::overview::set_watch_pulse,
            commands::overview::get_hidden_problems,
            commands::overview::set_hidden_problem,
            commands::overview::get_server_messages,
            commands::overview::add_server_message,
            commands::overview::change_server_message,
            commands::overview::clear_server_messages,
            commands::overview::get_overview,
            commands::inventory::get_server_summaries,
            commands::inventory::save_server_summary,
            commands::inventory::get_inventory,
            commands::inventory::get_server_visits,
            commands::inventory::plan_visits,
            commands::inventory::visit_server,
            commands::inventory::read_inventory_part,
            commands::disk::list_file_systems,
            commands::disk::measure_folder,
            commands::disk::get_container_disk_usage,
            commands::cleanup::get_cleanup_sizes,
            commands::cleanup::run_cleanup,
            commands::processes::list_processes,
            commands::processes::read_process,
            commands::processes::signal_process,
            commands::services::list_services,
            commands::services::read_service,
            commands::services::run_service_action,
            commands::cron_jobs::list_cron_jobs,
            commands::cron_jobs::forecast_cron_schedule,
            commands::cron_jobs::save_cron_job,
            commands::cron_jobs::run_cron_action,
            commands::packages::read_packages,
            commands::packages::search_packages,
            commands::packages::read_package,
            commands::packages::plan_package_change,
            commands::packages::run_package_change,
            commands::packages::check_package_change,
            commands::packages::refresh_package_lists,
            commands::security::get_security_state,
            commands::security::get_outdated_programs,
            commands::security::set_auto_updates,
            commands::accounts::read_accounts,
            commands::accounts::read_account_logins,
            commands::accounts::check_new_account,
            commands::accounts::create_account,
            commands::accounts::plan_account_removal,
            commands::accounts::remove_account,
            commands::accounts::set_account_lock,
            commands::accounts::set_account_password,
            commands::accounts::set_account_shell,
            commands::accounts::change_account_groups,
            commands::accounts::create_account_group,
            commands::accounts::delete_account_group,
            commands::authorized_keys::list_authorized_keys,
            commands::authorized_keys::read_key_settings,
            commands::authorized_keys::inspect_public_key,
            commands::authorized_keys::add_authorized_key,
            commands::authorized_keys::remove_authorized_key,
            commands::key_login::list_login_keys,
            commands::key_login::create_login_key,
            commands::key_login::switch_to_key,
            commands::firewall::read_firewall,
            commands::firewall::firewall_enable_plan,
            commands::firewall::check_firewall_rule,
            commands::firewall::add_firewall_rule,
            commands::firewall::remove_firewall_rule,
            commands::firewall::enable_firewall,
            commands::firewall::disable_firewall,
            commands::power::get_power_state,
            commands::power::check_access_after_reboot,
            commands::power::change_power,
            commands::power::cancel_power,
            commands::power::probe_boot,
            commands::containers::list_containers,
            commands::containers::read_container_load,
            commands::containers::list_images,
            commands::containers::list_volumes,
            commands::containers::list_networks,
            commands::containers::read_container,
            commands::containers::inspect_resource,
            commands::containers::run_container_action,
            commands::containers::create_container,
            commands::containers::pull_image,
            commands::containers::create_container_resource,
            commands::containers::remove_container_resource,
            commands::containers::container_exec,
            commands::compose::list_compose_projects,
            commands::compose::find_compose_files,
            commands::compose::read_compose_project,
            commands::compose::run_compose_action,
            commands::saved_commands::get_saved_commands,
            commands::saved_commands::save_saved_command,
            commands::saved_commands::delete_saved_command,
            commands::saved_commands::get_terminal_command,
            commands::saved_commands::run_saved_command,
            commands::tunnels::get_tunnels,
            commands::tunnels::get_tunnel_states,
            commands::tunnels::save_tunnel,
            commands::tunnels::delete_tunnel,
            commands::tunnels::start_tunnel,
            commands::tunnels::stop_tunnel,
            commands::logs::get_log_files,
            commands::logs::start_log_stream,
            commands::logs::log_stream_shown,
            commands::logs::close_log_stream,
            commands::sockets::read_sockets,
            commands::sockets::read_socket_owners,
            commands::files::read_remote_file,
            commands::files::write_remote_file,
            commands::files::list_remote_folder,
            commands::files::create_remote_folder,
            commands::files::create_remote_file,
            commands::files::rename_remote_path,
            commands::files::delete_remote_paths,
            commands::files::change_remote_access,
            commands::files::upload_path,
            commands::files::download_path,
            commands::terminal::start_terminal,
            commands::terminal::terminal_input,
            commands::terminal::terminal_resize,
            commands::terminal::terminal_seen,
            commands::terminal::get_terminal_job,
            commands::terminal::close_terminal,
        ]))
        .run(tauri::generate_context!())
        .expect("error while running servmgrbox application");
}

/// Открывает данные и показывает окно.
///
/// Окно открывается и без данных: в нём интерфейс объясняет, что случилось.
/// Остальные команды он в этом случае не вызывает.
fn prepare(app: &App) -> tauri::Result<()> {
    let failure = match AppState::open(&app.path().app_local_data_dir()?) {
        Ok(state) => {
            workspace::watch_vault(&state.store);
            app.manage(state);
            None
        }
        Err(error) => Some(error),
    };
    app.manage(StartupStatus(failure));
    let handle = app.handle().clone();
    // Окна уже может не быть: тогда сообщать некому.
    tunnels::on_change(move |report| {
        let _ = handle.emit("tunnel-changed", report);
    });
    #[cfg(target_os = "macos")]
    app_menu::install(app)?;
    if let Some(window) = app.get_webview_window("main") {
        window_place::place(&window);
        window.show()?;
    }
    Ok(())
}
