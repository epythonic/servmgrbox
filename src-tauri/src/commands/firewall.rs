//! Файрвол.

use crate::firewall::{
    FirewallActionResult, FirewallEnablePlan, FirewallRuleCheck, FirewallRuleResult, FirewallState,
    NewFirewallRule,
};
use crate::server_call::ServerCall;
use crate::{firewall, AppError};

/// Файрвол сервера, его правила и то, открыт ли порт SSH-соединения. Без
/// прав root отвечает, что состояние неизвестно, а не ошибкой.
#[tauri::command]
pub(crate) fn read_firewall(call: ServerCall) -> Result<FirewallState, AppError> {
    firewall::read(&call)
}

/// План включения файрвола: порт SSH и правило, которое будет добавлено.
/// На сервере ничего не меняет.
#[tauri::command]
pub(crate) fn firewall_enable_plan(call: ServerCall) -> Result<FirewallEnablePlan, AppError> {
    firewall::enable_plan(&call)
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
    call: ServerCall,
    rule: NewFirewallRule,
    accept_ssh_risk: Option<bool>,
) -> Result<FirewallRuleResult, AppError> {
    firewall::add_rule(&call, &rule, accept_ssh_risk.unwrap_or(false))
}

/// Удаляет правило файрвола по его тексту. `accept_ssh_risk` — отдельное
/// согласие на удаление правила, которое держит открытым порт SSH.
#[tauri::command]
pub(crate) fn remove_firewall_rule(
    call: ServerCall,
    id: String,
    accept_ssh_risk: Option<bool>,
) -> Result<FirewallRuleResult, AppError> {
    firewall::remove_rule(&call, &id, accept_ssh_risk.unwrap_or(false))
}

/// Включает файрвол с откатом по сроку. `expected_ssh_port` — порт из плана,
/// который видел пользователь.
#[tauri::command]
pub(crate) fn enable_firewall(
    call: ServerCall,
    expected_ssh_port: Option<u32>,
) -> Result<FirewallActionResult, AppError> {
    firewall::enable_now(&call, expected_ssh_port)
}

/// Выключает файрвол: все порты сервера становятся открытыми.
#[tauri::command]
pub(crate) fn disable_firewall(call: ServerCall) -> Result<FirewallActionResult, AppError> {
    firewall::disable_now(&call)
}
