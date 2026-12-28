//! Вход на сервер подписью ssh-agent.
//!
//! Обёртка `ssh2` подпись со стороны не принимает, а её собственный клиент
//! агента ждёт без срока, теряет часть подписи FIDO и не отличает отказ агента
//! от отказа сервера. Поэтому здесь напрямую вызывается одна функция libssh2.
//! Кроме `quit_request.rs`, это единственный модуль, где разрешён `unsafe`.
#![allow(unsafe_code)]

use crate::ssh_agent::{take, Agent, AgentFailure, Signature, Wait};
use ssh2::{ErrorCode, Session};
use std::ffi::{c_char, c_int, c_uchar, c_void, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Обратный вызов, которым libssh2 просит подпись
/// (`LIBSSH2_USERAUTH_PUBLICKEY_SIGN_FUNC` в `libssh2.h`).
type SignCallback = extern "C" fn(
    session: *mut c_void,
    signature: *mut *mut c_uchar,
    signature_length: *mut usize,
    data: *const c_uchar,
    data_length: usize,
    context: *mut *mut c_void,
) -> c_int;

extern "C" {
    /// Публичная функция `libssh2.h`; библиотеку собирает и подключает `ssh2`.
    fn libssh2_userauth_publickey(
        session: *mut c_void,
        username: *const c_char,
        key: *const c_uchar,
        key_length: usize,
        sign: SignCallback,
        context: *mut *mut c_void,
    ) -> c_int;
}

/// Почему войти не удалось.
#[derive(Debug)]
pub(crate) enum LoginFailure {
    /// Подписи нет: до сервера она не дошла.
    Agent(AgentFailure),
    /// Ответ сервера или пропавшая связь.
    Server(ssh2::Error),
}

/// Что нужно обратному вызову и что он узнал.
struct Context<'a> {
    agent: &'a Agent,
    key: &'a [u8],
    wait: &'a Wait,
    /// Почему подписи нет. libssh2 об этом говорит одним кодом на всё.
    failure: Option<AgentFailure>,
}

/// Каким алгоритмом сервер ждёт подпись. libssh2 обратному вызову его не
/// называет, но он записан в подписываемых данных (RFC 4252, раздел 7).
fn wanted_algorithm(mut data: &[u8]) -> Option<&[u8]> {
    const USERAUTH_REQUEST: u8 = 50;
    take(&mut data)?; // Идентификатор сеанса.
    data = data.strip_prefix(&[USERAUTH_REQUEST])?;
    take(&mut data)?; // Пользователь.
    take(&mut data)?; // Служба.
    (take(&mut data)? == b"publickey").then_some(())?;
    data = data.strip_prefix(&[1])?;
    take(&mut data)
}

/// Просьба к агенту подписать RSA не устаревшим SHA-1, а тем, чего ждёт сервер.
fn flags_for(algorithm: &[u8]) -> u32 {
    match algorithm {
        b"rsa-sha2-256" => 2,
        b"rsa-sha2-512" => 4,
        _ => 0,
    }
}

/// Подпись в том виде, в каком её ждёт libssh2: у ключей FIDO всё после
/// алгоритма как есть, у остальных — содержимое подписи без длины.
fn signature_body(wanted: &[u8], signature: &Signature) -> Option<Vec<u8>> {
    if signature.algorithm != wanted {
        return None;
    }
    if wanted.starts_with(b"sk-") {
        return Some(signature.rest.clone());
    }
    let mut rest = signature.rest.as_slice();
    take(&mut rest)
        .filter(|body| !body.is_empty())
        .map(<[u8]>::to_vec)
}

impl Context<'_> {
    /// Получает подпись этих данных у агента.
    fn sign(&self, data: &[u8]) -> Result<Vec<u8>, AgentFailure> {
        let wanted = wanted_algorithm(data).ok_or_else(|| {
            AgentFailure::Refused("the login request could not be read".to_string())
        })?;
        let signature = self
            .agent
            .sign(self.key, data, flags_for(wanted), self.wait)?;
        signature_body(wanted, &signature).ok_or_else(|| {
            AgentFailure::Refused(format!(
                "the agent signed with {} instead of {}",
                String::from_utf8_lossy(&signature.algorithm),
                String::from_utf8_lossy(wanted)
            ))
        })
    }
}

/// Превращает панику в отказ: ушедшая в код C, она завершила бы всё приложение.
fn without_panic(
    sign: impl FnOnce() -> Result<Vec<u8>, AgentFailure>,
) -> Result<Vec<u8>, AgentFailure> {
    catch_unwind(AssertUnwindSafe(sign))
        .unwrap_or_else(|_| Err(AgentFailure::Refused("the signing crashed".to_string())))
}

/// Отдаёт libssh2 подпись агента. Любой код, кроме нуля, прерывает вход.
extern "C" fn sign_with_agent(
    _session: *mut c_void,
    signature: *mut *mut c_uchar,
    signature_length: *mut usize,
    data: *const c_uchar,
    data_length: usize,
    context: *mut *mut c_void,
) -> c_int {
    // SAFETY: `context` — указатель, который `login` передал libssh2 и который
    // живёт до её возврата; других ссылок на `Context` в это время нет.
    let context = unsafe { &mut *(*context).cast::<Context<'_>>() };
    // SAFETY: libssh2 передаёт свой буфер и его длину, буфер живёт до конца
    // вызова.
    let data = unsafe { std::slice::from_raw_parts(data, data_length) };
    let body = match without_panic(|| context.sign(data)) {
        Ok(body) => body,
        Err(failure) => {
            context.failure = Some(failure);
            return -1;
        }
    };
    // SAFETY: libssh2 освобождает подпись своим `free`: сеанс создан обёрткой
    // `ssh2` без своих функций памяти. Память выделена ровно под `body`, а он
    // не пуст; места, куда пишутся указатель и длина, дала сама libssh2.
    unsafe {
        let memory = libc::malloc(body.len()).cast::<c_uchar>();
        if memory.is_null() {
            return -1;
        }
        std::ptr::copy_nonoverlapping(body.as_ptr(), memory, body.len());
        *signature = memory;
        *signature_length = body.len();
    }
    0
}

/// Входит на сервер ключом, который хранит агент. Серверу предлагается только
/// этот ключ, и если он его не знает, агента не спрашивают. Сеанс занят, пока
/// агент не ответит, но не дольше `wait`.
pub(crate) fn login(
    session: &Session,
    username: &str,
    key: &[u8],
    agent: &Agent,
    wait: &Wait,
) -> Result<(), LoginFailure> {
    let username = CString::new(username).map_err(|error| LoginFailure::Server(error.into()))?;
    let mut context = Context {
        agent,
        key,
        wait,
        failure: None,
    };
    let code = {
        let mut pointer = (&raw mut context).cast::<c_void>();
        let mut raw = session.raw();
        // SAFETY: сеанс заперт на всё время вызова, строка и ключ живут дольше
        // него, `pointer` указывает на `context`, а подпись и обратный вызов
        // повторяют объявление в `libssh2.h`.
        unsafe {
            libssh2_userauth_publickey(
                (&raw mut *raw).cast(),
                username.as_ptr(),
                key.as_ptr(),
                key.len(),
                sign_with_agent,
                &raw mut pointer,
            )
        }
    };
    match (context.failure, code) {
        (Some(failure), _) => Err(LoginFailure::Agent(failure)),
        (None, 0) => Ok(()),
        (None, _) => Err(LoginFailure::Server(
            ssh2::Error::last_session_error(session)
                .unwrap_or_else(|| ssh2::Error::from_errno(ErrorCode::Session(code))),
        )),
    }
}

#[cfg(all(test, unix))]
pub(crate) mod live_tests;

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::ssh_agent::put;
    use crate::ssh_agent::tests::{blob, signature_answer, FakeAgent};
    use std::time::Duration;

    /// Данные, которые libssh2 просит подписать.
    fn request(algorithm: &str) -> Vec<u8> {
        let mut data = Vec::new();
        put(&mut data, b"session");
        data.push(50);
        for part in [&b"root"[..], b"ssh-connection", b"publickey"] {
            put(&mut data, part);
        }
        data.push(1);
        put(&mut data, algorithm.as_bytes());
        put(&mut data, &blob("ssh-rsa"));
        data
    }

    /// Вызывает обратный вызов так, как это делает libssh2: код, подпись и
    /// причина отказа.
    fn call(reply: Option<Vec<u8>>, data: &[u8]) -> (c_int, Vec<u8>, Option<AgentFailure>) {
        let fake = FakeAgent::with_key(&blob("ssh-rsa"), reply);
        let agent = Agent::at(Some(&fake.path())).unwrap();
        let key = blob("ssh-rsa");
        let wait = Wait::for_at_most(Duration::from_millis(400));
        let mut context = Context {
            agent: &agent,
            key: &key,
            wait: &wait,
            failure: None,
        };
        let mut pointer = (&raw mut context).cast::<c_void>();
        let (mut signature, mut length) = (std::ptr::null_mut(), 0);
        let code = sign_with_agent(
            std::ptr::null_mut(),
            &raw mut signature,
            &raw mut length,
            data.as_ptr(),
            data.len(),
            &raw mut pointer,
        );
        let mut body = Vec::new();
        if !signature.is_null() {
            // SAFETY: память только что выделил обратный вызов, длина его же.
            unsafe {
                body.extend_from_slice(std::slice::from_raw_parts(signature, length));
                libc::free(signature.cast());
            }
        }
        (code, body, context.failure)
    }

    #[test]
    fn a_panic_while_signing_is_a_refusal() {
        assert!(matches!(
            without_panic(|| panic!("a test panic")),
            Err(AgentFailure::Refused(_))
        ));
    }

    #[test]
    fn the_algorithm_is_read_from_the_signed_data() {
        assert_eq!(
            wanted_algorithm(&request("rsa-sha2-512")),
            Some(&b"rsa-sha2-512"[..])
        );
        let whole = request("ssh-rsa");
        for length in 0..40 {
            assert_eq!(wanted_algorithm(&whole[..length]), None, "{length}");
        }
        assert_eq!(flags_for(b"rsa-sha2-512"), 4);
        assert_eq!(flags_for(b"rsa-sha2-256"), 2);
        assert_eq!(flags_for(b"ssh-ed25519"), 0);
    }

    #[test]
    fn a_signature_reaches_the_library() {
        let mut rest = Vec::new();
        put(&mut rest, b"signed");
        let answer = signature_answer("rsa-sha2-512", &rest);
        let (code, body, failure) = call(Some(answer), &request("rsa-sha2-512"));
        assert_eq!((code, body.as_slice(), failure), (0, &b"signed"[..], None));
    }

    /// Флаги и счётчик брелока идут за подписью, и терять их нельзя.
    #[test]
    fn a_fido_signature_keeps_its_flags_and_counter() {
        let name = "sk-ssh-ed25519@openssh.com";
        let mut rest = Vec::new();
        put(&mut rest, b"signed");
        rest.extend_from_slice(&[1, 0, 0, 0, 7]);
        let (code, body, _) = call(Some(signature_answer(name, &rest)), &request(name));
        assert_eq!((code, body), (0, rest));
    }

    #[test]
    fn every_failure_of_the_agent_stops_the_login() {
        let mut rest = Vec::new();
        put(&mut rest, b"signed");
        for (reply, wanted) in [
            (Some(vec![5]), ""),
            (
                Some(signature_answer("ssh-rsa", &rest)),
                "instead of rsa-sha2-512",
            ),
            (Some(signature_answer("rsa-sha2-512", b"x")), "instead of"),
        ] {
            let (code, body, failure) = call(reply, &request("rsa-sha2-512"));
            assert!(code != 0 && body.is_empty());
            let Some(AgentFailure::Refused(detail)) = failure else {
                panic!("{failure:?}");
            };
            assert!(detail.contains(wanted), "{detail}");
        }
        let (code, _, failure) = call(None, &request("rsa-sha2-512"));
        assert!(code != 0 && matches!(failure, Some(AgentFailure::Silent(_))));
        let (code, _, failure) = call(None, b"nonsense");
        assert!(code != 0 && matches!(failure, Some(AgentFailure::Refused(_))));
    }
}
