//! Файрвол.

use crate::app_state::AppState;
use crate::firewall::{
    FirewallActionResult, FirewallEnablePlan, FirewallRuleCheck, FirewallRuleResult, FirewallState,
    NewFirewallRule,
};
use crate::{firewall, AppError};
use tauri::State;

/// Файрвол сервера, его правила и то, открыт ли порт SSH-соединения. Без
/// прав root отвечает, что состояние неизвестно, а не ошибкой.
#[tauri::command]
pub(crate) fn read_firewall(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<FirewallState, AppError> {
    firewall::read(&state.store, &server_id, operation_id.as_deref())
}

/// План включения файрвола: порт SSH и правило, которое будет добавлено.
/// На сервере ничего не меняет.
#[tauri::command]
pub(crate) fn firewall_enable_plan(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<FirewallEnablePlan, AppError> {
    firewall::enable_plan(&state.store, &server_id, operation_id.as_deref())
}

/// Проверяет правило файрвола до отправки. Местная команда: к серверу не
/// обращается.
#[tauri::command]
pub(crate) fn check_firewall_rule(rule: NewFirewallRule) -> Result<FirewallRuleCheck, AppError> {
    firewall::check_rule(&rule)
}

/// Добавляет правило файрвола для порта. `accept_ssh_risk` — отдельное
/// согласие на запрет порта текущего SSH-соединения.
#[tauri::command]
pub(crate) fn add_firewall_rule(
    state: State<'_, AppState>,
    server_id: String,
    rule: NewFirewallRule,
    accept_ssh_risk: Option<bool>,
    operation_id: Option<String>,
) -> Result<FirewallRuleResult, AppError> {
    firewall::add_rule(
        &state.store,
        &server_id,
        &rule,
        accept_ssh_risk.unwrap_or(false),
        operation_id.as_deref(),
    )
}

/// Удаляет правило файрвола по его тексту. `accept_ssh_risk` — отдельное
/// согласие на удаление правила, которое держит открытым порт SSH.
#[tauri::command]
pub(crate) fn remove_firewall_rule(
    state: State<'_, AppState>,
    server_id: String,
    id: String,
    accept_ssh_risk: Option<bool>,
    operation_id: Option<String>,
) -> Result<FirewallRuleResult, AppError> {
    firewall::remove_rule(
        &state.store,
        &server_id,
        &id,
        accept_ssh_risk.unwrap_or(false),
        operation_id.as_deref(),
    )
}

/// Включает файрвол с откатом по сроку. `expected_ssh_port` — порт из плана,
/// который видел пользователь.
#[tauri::command]
pub(crate) fn enable_firewall(
    state: State<'_, AppState>,
    server_id: String,
    expected_ssh_port: Option<u32>,
    operation_id: Option<String>,
) -> Result<FirewallActionResult, AppError> {
    firewall::enable_now(
        &state.store,
        &server_id,
        expected_ssh_port,
        operation_id.as_deref(),
    )
}

/// Выключает файрвол: все порты сервера становятся открытыми.
#[tauri::command]
pub(crate) fn disable_firewall(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<FirewallActionResult, AppError> {
    firewall::disable_now(&state.store, &server_id, operation_id.as_deref())
}
