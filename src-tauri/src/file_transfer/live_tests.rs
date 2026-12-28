//! Проверки передачи на настоящем sshd; серверы и запуск описаны в
//! `remote_write::live_tests`.

use super::download::download;
use super::tests::Scratch;
use super::upload::{local_tree, upload, upload_folder, UploadPlan};
use super::{Destination, Transfer, TransferProgress};
use crate::app_error::Refusal;
use crate::file_failure::{FileFailure, FileReason};
use crate::remote_write::live_tests::{connect, sh, workspace};
use crate::remote_write::SshRemote;
use crate::server_path::ServerPath;
use crate::ssh::{Cancellation, SshClient};
use crate::AppError;
use std::cell::{Cell, RefCell};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

/// Загружает `source` в каталог сервера так же, как команда `upload_path`,
/// только на уже открытом соединении. Возвращает итог и последнее
/// сообщение о ходе передачи.
fn send(
    client: &mut SshClient,
    source: &Path,
    remote_root: &str,
    overwrite: bool,
) -> (Result<(), AppError>, TransferProgress) {
    let seen = RefCell::new(Vec::new());
    let report = |progress: &TransferProgress| seen.borrow_mut().push(progress.clone());
    let plan = UploadPlan::read(source).unwrap();
    let mut transfer = Transfer::new(&report, None);
    transfer.begin(plan.sizes());
    let mut remote = SshRemote::new(client).unwrap();
    let result = upload(
        &mut remote,
        &plan,
        &ServerPath::parse(remote_root).unwrap(),
        overwrite,
        &mut transfer,
    );
    transfer.finish();
    let last = seen.into_inner().pop().unwrap();
    (result, last)
}

/// Всё, что лежит в каталоге сервера: тип и путь относительно него.
fn listing(client: &mut SshClient, dir: &str) -> String {
    sh(
        client,
        &format!("cd '{dir}' && find . -mindepth 1 | sort | while IFS= read -r p; do if [ -L \"$p\" ]; then echo \"l $p\"; elif [ -d \"$p\" ]; then echo \"d $p\"; else echo \"f $p\"; fi; done"),
    )
}

/// Папка ложится в подкаталог со своим именем, а не россыпью в каталог
/// назначения (пункт 1.6 аудита).
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_folder_is_uploaded_into_a_subfolder_of_its_own() {
    let mut client = connect();
    let dir = workspace(&mut client, "upload-folder-new");
    sh(&mut client, &format!("echo outer > '{dir}/index.html'"));
    let scratch = Scratch::new();
    scratch.file("site/index.html", "hello");
    scratch.file("site/css/a.css", "ab");
    fs::create_dir_all(scratch.join("site/empty")).unwrap();

    let (result, last) = send(&mut client, &scratch.join("site"), &dir, false);

    assert_eq!(result, Ok(()));
    assert_eq!(
        listing(&mut client, &dir),
        "f ./index.html\nd ./site\nd ./site/css\nf ./site/css/a.css\nd ./site/empty\nf ./site/index.html"
    );
    assert_eq!(sh(&mut client, &format!("cat '{dir}/index.html'")), "outer");
    assert_eq!(
        sh(&mut client, &format!("cat '{dir}/site/index.html'")),
        "hello"
    );
    assert_eq!((last.completed_files, last.total_files), (2, 2));
    assert_eq!((last.completed_bytes, last.total_bytes), (7, 7));
}

/// Если каталог с таким именем уже есть, совпадающий файл назван в вопросе
/// о замене, и до согласия на сервер ничего не пишется. С согласием файл
/// заменяется, а соседи каталога назначения остаются.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_folder_merges_into_an_existing_one_only_after_consent() {
    let mut client = connect();
    let dir = workspace(&mut client, "upload-folder-merge");
    sh(
        &mut client,
        &format!("mkdir '{dir}/site' && echo old > '{dir}/site/index.html' && echo outer > '{dir}/index.html' && echo other > '{dir}/site/keep.txt'"),
    );
    let scratch = Scratch::new();
    scratch.file("site/index.html", "new");
    scratch.file("site/about.html", "about");

    let (refused, _) = send(&mut client, &scratch.join("site"), &dir, false);

    assert_eq!(
        refused.unwrap_err(),
        AppError::UploadConflict {
            paths: vec![format!("{dir}/site/index.html")],
            count: 1,
        }
    );
    assert_eq!(
        sh(&mut client, &format!("cat '{dir}/site/index.html'")),
        "old"
    );
    assert_eq!(
        listing(&mut client, &dir),
        "f ./index.html\nd ./site\nf ./site/index.html\nf ./site/keep.txt"
    );

    let (replaced, last) = send(&mut client, &scratch.join("site"), &dir, true);

    assert_eq!(replaced, Ok(()));
    assert_eq!(
        sh(&mut client, &format!("cat '{dir}/site/index.html'")),
        "new"
    );
    assert_eq!(
        sh(&mut client, &format!("cat '{dir}/site/about.html'")),
        "about"
    );
    assert_eq!(
        sh(&mut client, &format!("cat '{dir}/site/keep.txt'")),
        "other"
    );
    assert_eq!(sh(&mut client, &format!("cat '{dir}/index.html'")), "outer");
    assert_eq!((last.completed_files, last.total_files), (2, 2));
}

/// Ссылка на месте подкаталога отклоняет загрузку до первого файла: ни в
/// цель ссылки, ни в саму папку ничего не попадает.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_link_in_place_of_a_subfolder_refuses_the_upload() {
    let mut client = connect();
    let dir = workspace(&mut client, "upload-folder-link");
    sh(
        &mut client,
        &format!(
            "mkdir '{dir}/site' '{dir}/storage' && ln -s '{dir}/storage' '{dir}/site/uploads'"
        ),
    );
    let scratch = Scratch::new();
    scratch.file("site/uploads/a.txt", "a");
    scratch.file("site/z.txt", "z");

    for overwrite in [false, true] {
        let (result, _) = send(&mut client, &scratch.join("site"), &dir, overwrite);
        let error = result.unwrap_err();
        assert!(
            error.to_string().contains(&format!(
                "{dir}/site/uploads is a symbolic link on the server"
            )),
            "{error}"
        );
        assert_eq!(
            listing(&mut client, &dir),
            "d ./site\nl ./site/uploads\nd ./storage"
        );
    }
}

/// Ссылка на месте самой папки тоже отклоняет загрузку: косая черта в
/// конце пути не должна провести проверку сквозь ссылку.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_link_in_place_of_the_folder_itself_refuses_the_upload() {
    let mut client = connect();
    let dir = workspace(&mut client, "upload-folder-toplink");
    sh(
        &mut client,
        &format!("mkdir '{dir}/storage' && ln -s '{dir}/storage' '{dir}/site'"),
    );
    let scratch = Scratch::new();
    scratch.file("site/a.txt", "a");

    let (result, _) = send(&mut client, &scratch.join("site"), &dir, true);

    let error = result.unwrap_err();
    assert!(
        error
            .to_string()
            .contains(&format!("{dir}/site is a symbolic link on the server")),
        "{error}"
    );
    assert_eq!(listing(&mut client, &dir), "l ./site\nd ./storage");
}

/// Файл на месте папки остаётся как был, загрузка отклоняется.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_file_in_place_of_the_folder_refuses_the_upload() {
    let mut client = connect();
    let dir = workspace(&mut client, "upload-folder-file");
    sh(&mut client, &format!("echo precious > '{dir}/site'"));
    let scratch = Scratch::new();
    scratch.file("site/a.txt", "a");

    let (result, _) = send(&mut client, &scratch.join("site"), &dir, true);

    let error = result.unwrap_err();
    assert!(
        error.to_string().contains(&format!(
            "{dir}/site already exists on the server and is not a folder"
        )),
        "{error}"
    );
    assert_eq!(sh(&mut client, &format!("cat '{dir}/site'")), "precious");
}

/// Ссылка, подложенная уже после проверки, останавливает загрузку на этом
/// каталоге: в цель ссылки ничего не пишется, а сообщение говорит, что
/// переданное осталось на сервере.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_link_planted_after_the_check_stops_the_upload() {
    let mut client = connect();
    let dir = workspace(&mut client, "upload-folder-late-link");
    sh(
        &mut client,
        &format!(
            "mkdir '{dir}/site' '{dir}/storage' && ln -s '{dir}/storage' '{dir}/site/uploads'"
        ),
    );
    let scratch = Scratch::new();
    scratch.file("site/uploads/a.txt", "a");
    let source = scratch.join("site");
    let tree = local_tree(&source).unwrap();
    let report = |_: &TransferProgress| {};
    let mut transfer = Transfer::new(&report, None);
    let mut remote = SshRemote::new(&mut client).unwrap();

    // Ступень записи вызывается напрямую, как если бы проверка прошла до
    // появления ссылки.
    let result = upload_folder(
        &mut remote,
        &source,
        &tree,
        &ServerPath::parse(&format!("{dir}/site")).unwrap(),
        true,
        &mut transfer,
    );

    let error = result.unwrap_err();
    assert!(
        error
            .to_string()
            .contains("is a symbolic link on the server"),
        "{error}"
    );
    assert!(error.to_string().contains("stays on the server"), "{error}");
    assert_eq!(
        listing(&mut client, &dir),
        "d ./site\nl ./site/uploads\nd ./storage"
    );
}

/// Ссылка на локальный файл приходит на сервер обычным файлом, и счёт
/// файлов сходится.
#[cfg(unix)]
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_local_link_to_a_file_arrives_as_a_file() {
    let mut client = connect();
    let dir = workspace(&mut client, "upload-folder-local-link");
    let scratch = Scratch::new();
    let outside = scratch.file("outside.txt", "linked content");
    scratch.file("site/plain.txt", "plain");
    std::os::unix::fs::symlink(&outside, scratch.join("site/link.txt")).unwrap();

    let (result, last) = send(&mut client, &scratch.join("site"), &dir, false);

    assert_eq!(result, Ok(()));
    assert_eq!(
        listing(&mut client, &dir),
        "d ./site\nf ./site/link.txt\nf ./site/plain.txt"
    );
    assert_eq!(
        sh(&mut client, &format!("cat '{dir}/site/link.txt'")),
        "linked content"
    );
    assert_eq!((last.completed_files, last.total_files), (2, 2));
}

/// Один файл загружается под своим именем; без согласия существующий файл
/// не заменяется, а каталог на его месте отклоняет загрузку.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_single_file_is_uploaded_under_its_own_name() {
    let mut client = connect();
    let dir = workspace(&mut client, "upload-file");
    let scratch = Scratch::new();
    let file = scratch.file("notes .txt", "first");

    assert_eq!(send(&mut client, &file, &dir, false).0, Ok(()));
    assert_eq!(sh(&mut client, &format!("cat '{dir}/notes .txt'")), "first");

    fs::write(&file, "second").unwrap();
    let conflict = send(&mut client, &file, &dir, false).0.unwrap_err();
    assert!(
        matches!(conflict, AppError::UploadConflict { .. }),
        "{conflict}"
    );
    assert_eq!(sh(&mut client, &format!("cat '{dir}/notes .txt'")), "first");

    assert_eq!(send(&mut client, &file, &dir, true).0, Ok(()));
    assert_eq!(
        sh(&mut client, &format!("cat '{dir}/notes .txt'")),
        "second"
    );

    sh(&mut client, &format!("mkdir '{dir}/taken'"));
    let taken = scratch.file("taken", "x");
    let error = send(&mut client, &taken, &dir, false).0.unwrap_err();
    assert!(
        error.to_string().contains("is a folder on the server"),
        "{error}"
    );
}

/// Скачивает `source` так же, как команда `download_path`, на уже открытом
/// соединении. Возвращает последнее сообщение о ходе передачи.
fn fetch(
    client: &mut SshClient,
    source: &str,
    destination: Destination,
) -> Result<TransferProgress, AppError> {
    let last = RefCell::new(None);
    let report = |progress: &TransferProgress| {
        last.replace(Some(progress.clone()));
    };
    let mut transfer = Transfer::new(&report, None);
    let result = download(
        &client.sftp().unwrap(),
        &ServerPath::parse(source).unwrap(),
        &destination,
        &mut transfer,
    );
    transfer.finish();
    result.map(|()| last.take().unwrap())
}

/// Имена всего, что лежит в локальном каталоге, по порядку.
fn local_names(path: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(path)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    names
}

/// Папка скачивается в подкаталог со своим именем, файл — в названный
/// путь; временных файлов после успеха не остаётся.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_folder_and_a_file_are_downloaded() {
    let mut client = connect();
    let dir = workspace(&mut client, "download");
    sh(
        &mut client,
        &format!("mkdir -p '{dir}/src/sub' && printf alpha > '{dir}/src/a.txt' && printf beta > '{dir}/src/sub/b.txt'"),
    );
    let scratch = Scratch::new();

    let folder = fetch(
        &mut client,
        &format!("{dir}/src"),
        Destination::Into(scratch.join("into")),
    )
    .unwrap();

    assert_eq!((folder.completed_files, folder.total_files), (2, 2));
    assert_eq!((folder.completed_bytes, folder.total_bytes), (9, 9));
    assert_eq!(local_names(&scratch.join("into")), ["src"]);
    assert_eq!(
        fs::read_to_string(scratch.join("into/src/a.txt")).unwrap(),
        "alpha"
    );
    assert_eq!(
        fs::read_to_string(scratch.join("into/src/sub/b.txt")).unwrap(),
        "beta"
    );

    let file = fetch(
        &mut client,
        &format!("{dir}/src/a.txt"),
        Destination::Exactly(scratch.join("files/one.txt")),
    )
    .unwrap();

    assert_eq!((file.completed_files, file.completed_bytes), (1, 5));
    assert_eq!(local_names(&scratch.join("files")), ["one.txt"]);
    assert_eq!(
        fs::read_to_string(scratch.join("files/one.txt")).unwrap(),
        "alpha"
    );

    // Файл среди нескольких записей появляется в папке под своим именем.
    fetch(
        &mut client,
        &format!("{dir}/src/a.txt"),
        Destination::Into(scratch.join("files")),
    )
    .unwrap();
    assert_eq!(local_names(&scratch.join("files")), ["a.txt", "one.txt"]);
}

/// Существующее назначение не заменяется, а отменённое скачивание убирает
/// за собой временный каталог и каталоги, которые успело создать.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_failed_download_leaves_nothing_behind() {
    let mut client = connect();
    let dir = workspace(&mut client, "download-failed");
    sh(
        &mut client,
        &format!("mkdir '{dir}/src' && printf alpha > '{dir}/src/a.txt' && printf beta > '{dir}/src/b.txt'"),
    );
    let scratch = Scratch::new();
    let existing = scratch.file("mine.txt", "mine");

    let refused = fetch(
        &mut client,
        &format!("{dir}/src/a.txt"),
        Destination::Exactly(existing.clone()),
    )
    .unwrap_err();

    assert!(refused.to_string().contains("already exists"), "{refused}");
    assert_eq!(fs::read_to_string(&existing).unwrap(), "mine");

    // Отмена приходит после первой переданной части: к этому времени
    // каталоги назначения и временный каталог уже созданы.
    let cancellation = Cancellation::default();
    let report = |progress: &TransferProgress| {
        if progress.completed_bytes > 0 {
            cancellation.request();
        }
    };
    let mut transfer = Transfer::new(&report, None);
    transfer.cancellation = cancellation.clone();
    let result = download(
        &client.sftp().unwrap(),
        &ServerPath::parse(&format!("{dir}/src")).unwrap(),
        &Destination::Into(scratch.join("new/deep")),
        &mut transfer,
    );

    assert_eq!(result, Err(AppError::CANCELLED));
    assert_eq!(local_names(&scratch.join("")), ["mine.txt"]);
}

/// Ссылка на файл скачивается файлом, пустая папка остаётся, имена с пробелами и
/// файл длиннее одной части доходят точно.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_folder_arrives_as_it_is() {
    let mut client = connect();
    let dir = workspace(&mut client, "download-whole");
    sh(
        &mut client,
        &format!("mkdir -p '{dir}/src/empty' '{dir}/src/ two ' && printf real > '{dir}/outside' && ln -s ../outside '{dir}/src/link' && head -c 700000 /dev/zero | tr '\\0' z > '{dir}/src/ two /long'"),
    );
    let scratch = Scratch::new();
    let done = fetch(
        &mut client,
        &format!("{dir}/src"),
        Destination::Into(scratch.join("in")),
    )
    .unwrap();
    assert_eq!((done.completed_files, done.total_files), (2, 2));
    assert_eq!((done.completed_bytes, done.total_bytes), (700_004, 700_004));
    let arrived = scratch.join("in/src");
    assert_eq!(local_names(&arrived), [" two ", "empty", "link"]);
    assert!(fs::symlink_metadata(arrived.join("link"))
        .unwrap()
        .is_file());
    assert_eq!(
        fs::read(arrived.join(" two /long")).unwrap(),
        vec![b'z'; 700_000]
    );
    assert!(local_names(&arrived.join("empty")).is_empty());
}

/// То, чего скачать нельзя, названо сразу и до первой записи на этом компьютере:
/// чтение из канала, у которого нет писателя, не кончилось бы.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_what_cannot_be_downloaded_is_named_at_once() {
    let mut client = connect();
    let dir = workspace(&mut client, "download-odd");
    let scratch = Scratch::new();
    let mut refused = |make: &str, source: &str, words: &str| {
        sh(
            &mut client,
            &format!("rm -rf '{dir}/src' '{dir}/other'; mkdir '{dir}/src' '{dir}/other' && cd '{dir}/src' && printf a > a && {make}"),
        );
        let since = Instant::now();
        let error = fetch(&mut client, source, Destination::Into(scratch.join("in")))
            .unwrap_err()
            .to_string();
        assert!(error.contains(words), "{make}: {error}");
        assert!(since.elapsed() < Duration::from_secs(3), "{make}");
        assert!(!scratch.join("in").exists(), "{make}");
    };
    let folder = format!("{dir}/src");
    refused("mkfifo odd", &folder, "src/odd is not a regular file");
    refused(
        "ln -s ../other odd",
        &folder,
        "src/odd is a link to a folder",
    );
    refused(
        "ln -s nowhere odd",
        &folder,
        "src/odd is a link that could not be followed",
    );
    refused("mkfifo b && ln -s b odd", &folder, " is not a regular file");
    refused(
        "mkfifo odd",
        &format!("{folder}/odd"),
        "is not a regular file",
    );
    refused("true", "/dev/null", "is not a regular file");

    let missing = ServerPath::new(&format!("{folder}/missing"));
    let error = fetch(
        &mut client,
        &missing.text(),
        Destination::Into(scratch.join("in")),
    )
    .unwrap_err();
    let failure = FileFailure::of(&error).unwrap();
    assert_eq!(failure.reason, FileReason::NotFound);
    assert_eq!(failure.path, missing.text());
}

/// Получатель сообщений, который рвёт соединение `client` после первой части:
/// убивает его процесс sshd через второе соединение.
fn cutting<'a>(client: &mut SshClient, cut: &'a Cell<bool>) -> impl Fn(&TransferProgress) + 'a {
    let session = sh(client, "echo $PPID");
    let killer = RefCell::new(connect());
    move |progress| {
        if progress.completed_bytes > 0 && !cut.replace(true) {
            sh(&mut killer.borrow_mut(), &format!("kill -9 {session}"));
        }
    }
}

/// Обрыв связи посреди файла не оставляет на этом компьютере ничего.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_lost_connection_leaves_no_half_of_a_download() {
    let mut client = connect();
    let dir = workspace(&mut client, "download-cut");
    sh(
        &mut client,
        &format!("mkdir '{dir}/src' && head -c 60000000 /dev/zero > '{dir}/src/big'"),
    );
    let scratch = Scratch::new();
    let cut = Cell::new(false);
    let report = cutting(&mut client, &cut);
    let mut transfer = Transfer::new(&report, None);
    let result = download(
        &client.sftp().unwrap(),
        &ServerPath::parse(&format!("{dir}/src")).unwrap(),
        &Destination::Into(scratch.join("new")),
        &mut transfer,
    );
    let error = result.unwrap_err();
    assert!(cut.get() && !error.is_cancelled(), "{error}");
    assert!(error.to_string().contains("src/big"), "{error}");
    assert!(local_names(&scratch.join("")).is_empty());
}

/// Обрыв связи посреди загрузки не трогает прежний файл на сервере.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_lost_connection_leaves_the_old_file_on_the_server() {
    let mut client = connect();
    let dir = workspace(&mut client, "upload-cut");
    sh(&mut client, &format!("printf old > '{dir}/big'"));
    let scratch = Scratch::new();
    let source = scratch.join("big");
    fs::write(&source, vec![b'n'; 60_000_000]).unwrap();
    let cut = Cell::new(false);
    let report = cutting(&mut client, &cut);
    let mut transfer = Transfer::new(&report, None);
    let result = upload(
        &mut SshRemote::new(&mut client).unwrap(),
        &UploadPlan::read(&source).unwrap(),
        &ServerPath::parse(&dir).unwrap(),
        true,
        &mut transfer,
    );
    let error = result.unwrap_err();
    assert!(cut.get() && !error.is_cancelled(), "{error}");
    assert_eq!(sh(&mut connect(), &format!("cat '{dir}/big'")), "old");
}
