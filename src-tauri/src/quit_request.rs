//! Просьба системы завершиться: из Dock, при выходе из системы, перезагрузке и
//! выключении Mac.
//!
//! AppKit спрашивает об этом делегата приложения. Делегат принадлежит tao, и
//! нужного метода у него нет, поэтому приложение закрывалось без вопроса и
//! обрывало программы в терминалах. Метод добавляется здесь, при запуске.
//! Кроме `agent_login.rs`, это единственный модуль, где разрешён `unsafe`.
#![allow(unsafe_code)]

use objc2::ffi::class_addMethod;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{msg_send, sel, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSApplicationTerminateReply};
use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventManager};
use std::ffi::CStr;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::OnceLock;

/// Метод, которым AppKit спрашивает, можно ли завершиться.
type ShouldTerminate =
    extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) -> NSApplicationTerminateReply;

/// Подпись метода для Objective-C: число без знака, сам объект, имя метода, приложение.
const SIGNATURE: &CStr = c"Q@:@";

/// Просит окно закрыться; окно отвечает через `answer`.
static ASK: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
/// Система ждёт ответа.
static WAITING: AtomicBool = AtomicBool::new(false);
/// Завершиться велит сама система: выход, перезагрузка или выключение.
static BY_SYSTEM: AtomicBool = AtomicBool::new(false);
/// Номер последней просьбы системы.
static NUMBER: AtomicU64 = AtomicU64::new(0);
/// Номер последней просьбы, о которой узнал интерфейс.
static HEARD: AtomicU64 = AtomicU64::new(0);

/// Отвечает системе «позже» и просит окно закрыться. Пока ответа нет, AppKit
/// других просьб не передаёт, даже о выключении, поэтому на просьбу пользователя
/// окно отвечает, как только показало вопрос. Паника не должна выйти в код Objective-C.
extern "C-unwind" fn should_terminate(
    _delegate: &AnyObject,
    _name: Sel,
    _application: *mut AnyObject,
) -> NSApplicationTerminateReply {
    let asked = catch_unwind(AssertUnwindSafe(|| {
        let Some(ask) = ASK.get() else { return false };
        if !WAITING.swap(true, Ordering::SeqCst) {
            BY_SYSTEM.store(reason().is_some_and(is_system), Ordering::SeqCst);
            NUMBER.fetch_add(1, Ordering::SeqCst);
            ask();
        }
        true
    }));
    if asked.unwrap_or(false) {
        NSApplicationTerminateReply::TerminateLater
    } else {
        WAITING.store(false, Ordering::SeqCst);
        NSApplicationTerminateReply::TerminateNow
    }
}

/// Причина завершения из события, которое сейчас разбирает приложение
/// (`kAEQuitReason`). `None`, если события нет или причина не названа: так бывает,
/// когда «Завершить» выбрал сам пользователь.
fn reason() -> Option<u32> {
    const QUIT_REASON: u32 = u32::from_be_bytes(*b"why?");
    let event = NSAppleEventManager::sharedAppleEventManager().currentAppleEvent()?;
    // SAFETY: метод принимает код из четырёх байт и возвращает описание или nil;
    // готовая обёртка потребовала бы ещё одной библиотеки ради этого кода.
    let reason: Option<Retained<NSAppleEventDescriptor>> =
        unsafe { msg_send![&*event, attributeDescriptorForKeyword: QUIT_REASON] };
    let reason = reason?;
    let code = reason.enumCodeValue();
    Some(if code == 0 {
        reason.typeCodeValue()
    } else {
        code
    })
}

/// Коды выхода из системы, перезагрузки и выключения из `AERegistry.h`.
/// Незнакомый код считается просьбой пользователя: лишний вопрос дешевле обрыва.
fn is_system(code: u32) -> bool {
    matches!(
        &code.to_be_bytes(),
        b"logo" | b"rlgo" | b"rrst" | b"rsdn" | b"rest" | b"shut"
    )
}

/// Добавляет классу метод завершения. `false`, если он у класса уже есть: новая
/// версия tao могла завести свой, и подменять его нельзя.
fn add_method(class: &AnyClass) -> bool {
    let name = sel!(applicationShouldTerminate:);
    if class.instance_method(name).is_some() {
        return false;
    }
    let method: ShouldTerminate = should_terminate;
    // SAFETY: подпись метода совпадает с `SIGNATURE` и с объявлением AppKit, а
    // класс, полученный от живого объекта, существует до конца программы.
    unsafe {
        let method = std::mem::transmute::<ShouldTerminate, Imp>(method);
        class_addMethod(
            std::ptr::from_ref(class).cast_mut(),
            name,
            method,
            SIGNATURE.as_ptr(),
        )
        .as_bool()
    }
}

/// Начинает спрашивать `ask`, когда система просит завершиться. Вызывается один
/// раз из главного потока, когда приложение уже создано. `false`, если поставить
/// вопрос не удалось: приложение тогда завершается сразу, как раньше.
pub(crate) fn install(ask: impl Fn() + Send + Sync + 'static) -> bool {
    let Some(main) = MainThreadMarker::new() else {
        return false;
    };
    let Some(delegate) = NSApplication::sharedApplication(main).delegate() else {
        return false;
    };
    let delegate: &AnyObject = (*delegate).as_ref();
    ASK.set(Box::new(ask)).is_ok() && add_method(delegate.class())
}

/// Номер просьбы, на которую сейчас отвечают.
pub(crate) fn number() -> u64 {
    NUMBER.load(Ordering::SeqCst)
}

/// Интерфейс узнал о просьбе и ответит на неё сам, сколько бы ни думал человек.
/// `true`, если завершиться велит система, а не пользователь.
pub(crate) fn heard() -> bool {
    HEARD.store(number(), Ordering::SeqCst);
    WAITING.load(Ordering::SeqCst) && BY_SYSTEM.load(Ordering::SeqCst)
}

/// Не узнал ли интерфейс о просьбе `asked`, на которую система всё ещё ждёт ответа.
fn is_unheard(asked: u64) -> bool {
    WAITING.load(Ordering::SeqCst) && number() == asked && HEARD.load(Ordering::SeqCst) != asked
}

/// Соглашается за интерфейс, который не отозвался на просьбу `asked`: зависшее
/// окно не должно мешать закрыть приложение и выключить компьютер. Вызывается
/// только из главного потока.
pub(crate) fn give_up(asked: u64) {
    if is_unheard(asked) {
        answer(true);
    }
}

/// Отвечает системе, если она ждёт. Вызывается только из главного потока.
/// После согласия программа завершается.
pub(crate) fn answer(agreed: bool) {
    if !WAITING.swap(false, Ordering::SeqCst) {
        return;
    }
    if let Some(main) = MainThreadMarker::new() {
        NSApplication::sharedApplication(main).replyToApplicationShouldTerminate(agreed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2::runtime::ClassBuilder;
    use objc2::ClassType;
    use objc2_app_kit::NSResponder;

    /// Метод появляется у класса, у которого его нет, и отвечает «сейчас», пока
    /// спрашивать некого. Второй раз он не ставится: так же не тронут и метод,
    /// который заведёт сам tao.
    #[test]
    fn the_method_is_added_once_and_answers() {
        let class = ClassBuilder::new(
            c"QuitRequestTest",
            NSResponder::class().superclass().unwrap(),
        )
        .unwrap()
        .register();
        assert!(add_method(class));
        assert!(!add_method(class));
        // SAFETY: класс только что создан от NSObject, и метод принимает одно приложение, здесь пустое.
        let reply: NSApplicationTerminateReply = unsafe {
            let object: objc2::rc::Retained<AnyObject> = msg_send![class, new];
            msg_send![&*object, applicationShouldTerminate: std::ptr::null_mut::<AnyObject>()]
        };
        assert_eq!(reply, NSApplicationTerminateReply::TerminateNow);
    }

    /// За интерфейс отвечают, только если он не отозвался именно на эту просьбу.
    #[test]
    fn only_an_unheard_request_is_answered_for_the_interface() {
        let first = NUMBER.fetch_add(1, Ordering::SeqCst) + 1;
        assert!(!is_unheard(first), "nobody waits for an answer");
        WAITING.store(true, Ordering::SeqCst);
        assert!(is_unheard(first));
        heard();
        assert!(!is_unheard(first));
        let second = NUMBER.fetch_add(1, Ordering::SeqCst) + 1;
        assert!(!is_unheard(first), "the request is over");
        assert!(is_unheard(second));
        WAITING.store(false, Ordering::SeqCst);
    }

    /// Система — это выход, перезагрузка и выключение; «завершить все» и незнакомое
    /// выбирает пользователь.
    #[test]
    fn only_the_end_of_the_session_is_the_system() {
        for word in [b"logo", b"rlgo", b"rrst", b"rsdn", b"rest", b"shut"] {
            assert!(is_system(u32::from_be_bytes(*word)), "{word:?}");
        }
        for word in [b"quia", b"quit", b"\0\0\0\0"] {
            assert!(!is_system(u32::from_be_bytes(*word)), "{word:?}");
        }
        assert_eq!(reason(), None, "no event is being handled");
    }

    /// `unsafe` разрешают себе только два модуля.
    #[test]
    fn only_two_modules_allow_unsafe() {
        let mut folders = vec![std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src"
        ))];
        let mut found = Vec::new();
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else if std::fs::read_to_string(&path).is_ok_and(|text| {
                    text.lines()
                        .any(|line| line.starts_with("#![allow(unsafe_code"))
                }) {
                    found.push(path.file_name().unwrap().to_string_lossy().into_owned());
                }
            }
        }
        found.sort();
        assert_eq!(found, ["agent_login.rs", "quit_request.rs"]);
    }
}
