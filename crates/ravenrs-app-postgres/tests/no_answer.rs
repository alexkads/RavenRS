//! What a commit says when the connection goes away while it waits for the answer (#1402). No real
//! server hangs up at that moment when asked, so these need no database: they talk to one that knows
//! enough of the protocol to open a transaction, and that answers the `COMMIT` as each test says.
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread::JoinHandle;
use std::time::Duration;

use ravenrs_app::{ObjectSpace, SpaceError};
use ravenrs_app_postgres::{PostgresBackend, PostgresDatabase};
use ravenrs_app_sql::{SqlBackend, SqlError};

/// A message as the protocol has it: what kind it is, its length, which counts itself, and what it
/// holds.
fn message(kind: u8, held: &[u8]) -> Vec<u8> {
    let mut message = vec![kind];
    message.extend(u32::try_from(held.len() + 4).unwrap().to_be_bytes());
    message.extend(held);
    message
}

/// The end of an answer, saying whether a transaction is open (`T`) or not (`I`).
fn ready(state: u8) -> Vec<u8> {
    message(b'Z', &[state])
}

fn done(statement: &str, state: u8) -> Vec<u8> {
    [message(b'C', format!("{statement}\0").as_bytes()), ready(state)].concat()
}

/// What a server being shut down says before it hangs up.
fn shut_down() -> Vec<u8> {
    message(b'E', b"SFATAL\0VFATAL\0C57P01\0Mterminating connection due to administrator command\0\0")
}

/// What a message holds, once its kind was read. The first one a client sends has no kind.
fn read_body(socket: &mut TcpStream) -> Option<Vec<u8>> {
    let mut length = [0; 4];
    socket.read_exact(&mut length).ok()?;
    let mut held = vec![0; u32::from_be_bytes(length).checked_sub(4)? as usize];
    socket.read_exact(&mut held).ok()?;
    Some(held)
}

/// A server that answers the `COMMIT` with this, or hangs up if it is empty. Gives its address and,
/// once the connection is over, every statement it was sent.
fn server(on_commit: Vec<u8>) -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("postgresql://raven@{}/app?sslmode=disable", listener.local_addr().unwrap());
    let serving = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        // Only so that a mistake here fails instead of waiting forever.
        socket.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
        socket.set_nodelay(true).unwrap();
        read_body(&mut socket).unwrap();
        socket.write_all(&[message(b'R', &[0; 4]), ready(b'I')].concat()).unwrap();

        let mut asked = Vec::new();
        let mut kind = [0];
        while socket.read_exact(&mut kind).is_ok() {
            let Some(held) = read_body(&mut socket) else { break };
            match kind[0] {
                b'Q' => {}
                // A statement being prepared, which only gets an answer after its `S`.
                b'P' | b'D' => continue,
                _ => break,
            }
            let statement = String::from_utf8_lossy(&held).trim_end_matches('\0').to_owned();
            let answer = match statement.as_str() {
                "BEGIN" => done("BEGIN", b'T'),
                "COMMIT" => on_commit.clone(),
                "ROLLBACK" if on_commit.ends_with(&ready(b'I')) => done("ROLLBACK", b'I'),
                _ => Vec::new(),
            };
            asked.push(statement);
            if answer.is_empty() || socket.write_all(&answer).is_err() {
                break;
            }
        }
        asked
    });
    (address, serving)
}

/// Commits on that server: what the space says, and every statement the server was sent.
fn commit(on_commit: Vec<u8>) -> (Result<(), SpaceError>, Vec<String>) {
    let (address, serving) = server(on_commit);
    let database = PostgresDatabase::builder(PostgresBackend::connect(&address).unwrap()).build();
    let said = database.space().commit();
    // Hangs up, for the server to stop if it did not yet.
    drop(database);
    (said, serving.join().unwrap())
}

/// What is said of a commit nobody can tell about, which is the only thing this takes.
fn doubt(said: Result<(), SpaceError>) -> String {
    match said {
        Err(SpaceError::Unknown(why)) => why,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_connection_that_drops_on_the_commit_leaves_it_unknown() {
    let (said, asked) = commit(Vec::new());
    let why = doubt(said);
    assert!(why.contains("may have been saved"), "{why}");
    assert_eq!(asked, ["BEGIN", "COMMIT"], "and the commit is not sent again");
}

#[test]
fn a_server_shut_down_on_the_commit_leaves_it_unknown_too() {
    let (said, asked) = commit(shut_down());
    let why = doubt(said);
    assert!(why.contains("terminating connection due to administrator command"), "{why}");
    // It was still listening, so it was what it said that told, and not the connection.
    assert_eq!(asked, ["BEGIN", "COMMIT", "ROLLBACK"]);
}

#[test]
fn a_commit_confirmed_just_before_the_server_went_away_is_never_a_failure() {
    // One write, so the driver reads it all at once and gives the last error, though the commit was
    // kept. Nothing promises one read, though: in two, the commit just goes well.
    let (said, asked) = commit([done("COMMIT", b'I'), shut_down()].concat());
    assert!(matches!(said, Ok(()) | Err(SpaceError::Unknown(_))), "{said:?}");
    assert_eq!(asked, ["BEGIN", "COMMIT"]);
}

#[test]
fn a_pooler_that_lost_its_server_leaves_the_same_doubt() {
    // As PgBouncer says it, without the severity that is never translated.
    let (said, asked) = commit(message(b'E', b"SFATAL\0C08P01\0Mserver conn crashed?\0\0"));
    let why = doubt(said);
    assert!(why.contains("server conn crashed?"), "{why}");
    assert_eq!(asked, ["BEGIN", "COMMIT", "ROLLBACK"]);
}

#[test]
fn what_the_server_refuses_on_the_commit_is_an_answer() {
    let refused = message(b'E', b"SERROR\0VERROR\0C23503\0Mviolates a foreign key constraint\0\0");
    let (said, asked) = commit([refused, ready(b'I')].concat());
    assert_eq!(said, Err(SpaceError::Storage("something else points to this record".to_owned())));
    assert_eq!(asked, ["BEGIN", "COMMIT", "ROLLBACK"]);
}

#[test]
fn a_connection_lost_before_the_commit_is_no_doubt() {
    let (address, serving) = server(Vec::new());
    let backend = PostgresBackend::connect(&address).unwrap();
    backend.batch("BEGIN").unwrap();
    // The server hangs up on this one.
    let lost = backend.execute("DELETE FROM notes", &[]);
    assert!(matches!(lost, Err(SqlError::Other(_))), "{lost:?}");
    let said = backend.batch("COMMIT");
    assert!(matches!(said, Err(SqlError::Other(_))), "{said:?}");
    assert_eq!(serving.join().unwrap(), ["BEGIN"], "the commit never left");
}
