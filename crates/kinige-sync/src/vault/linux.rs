use super::{SecretBytes, VaultError, validate};
use std::collections::HashMap;
use std::io;
use std::time::Duration;
use zbus::blocking::{Connection, Proxy, connection::Builder};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

const BUS: &str = "org.freedesktop.secrets";
const ROOT: &str = "/org/freedesktop/secrets";
const SERVICE: &str = "org.freedesktop.Secret.Service";
const SESSION: &str = "org.freedesktop.Secret.Session";
const COLLECTION: &str = "org.freedesktop.Secret.Collection";
const ITEM: &str = "org.freedesktop.Secret.Item";

struct SessionGuard<'a> {
    connection: &'a Connection,
    path: OwnedObjectPath,
}

impl Drop for SessionGuard<'_> {
    fn drop(&mut self) {
        if let Ok(session) = Proxy::new(self.connection, BUS, self.path.as_str(), SESSION) {
            let _: Result<(), zbus::Error> = session.call("Close", &());
        }
    }
}

type Attributes<'a> = HashMap<&'a str, &'a str>;
type SecretTuple = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

pub(super) fn load(service: &str, slot: &str) -> Result<Option<SecretBytes>, VaultError> {
    let connection = connect()?;
    let proxy = proxy(&connection, ROOT, SERVICE)?;
    let Some(path) = find(&proxy, &attributes(service, slot))? else {
        return Ok(None);
    };
    let session = open_session(&connection, &proxy)?;
    let item = proxy_at(&connection, path, ITEM)?;
    let (session_path, params, bytes, _): SecretTuple = item
        .call("GetSecret", &(&session.path,))
        .map_err(classify)?;
    let kept = validate(bytes)?;
    if session.path != session_path || !params.is_empty() {
        return Err(VaultError::Corrupt);
    }
    Ok(Some(kept))
}

pub(super) fn replace(service: &str, slot: &str, bytes: &SecretBytes) -> Result<(), VaultError> {
    let connection = connect()?;
    let service_proxy = proxy(&connection, ROOT, SERVICE)?;
    let attributes = attributes(service, slot);
    let previous = find(&service_proxy, &attributes)?;
    let session = open_session(&connection, &service_proxy)?;
    let secret = (
        &session.path,
        &[] as &[u8],
        bytes.as_slice(),
        "application/octet-stream",
    );
    if let Some(path) = previous {
        let item = proxy_at(&connection, path, ITEM)?;
        return item.call("SetSecret", &(secret,)).map_err(classify);
    }
    let path: OwnedObjectPath = service_proxy
        .call("ReadAlias", &("default",))
        .map_err(classify)?;
    if path.as_str() == "/" {
        return Err(VaultError::Unavailable);
    }
    let default = proxy_at(&connection, path, COLLECTION)?;
    let properties = HashMap::from([
        (
            "org.freedesktop.Secret.Item.Label",
            Value::new("Kinige sync"),
        ),
        (
            "org.freedesktop.Secret.Item.Attributes",
            Value::new(attributes),
        ),
    ]);
    let (item, prompt): (OwnedObjectPath, OwnedObjectPath) = default
        .call("CreateItem", &(properties, secret, true))
        .map_err(classify)?;
    if item.as_str() == "/" || prompt.as_str() != "/" {
        return Err(VaultError::Denied);
    }
    Ok(())
}

pub(super) fn remove(service: &str, slot: &str) -> Result<(), VaultError> {
    let connection = connect()?;
    let service_proxy = proxy(&connection, ROOT, SERVICE)?;
    if let Some(path) = find(&service_proxy, &attributes(service, slot))? {
        let item = proxy_at(&connection, path, ITEM)?;
        let prompt: OwnedObjectPath = item.call("Delete", &()).map_err(classify)?;
        if prompt.as_str() != "/" {
            return Err(VaultError::Denied);
        }
    }
    Ok(())
}

fn connect() -> Result<Connection, VaultError> {
    Builder::session()
        .map_err(classify)?
        .method_timeout(Duration::from_secs(10))
        .build()
        .map_err(classify)
}

fn proxy<'a>(
    connection: &Connection,
    path: &'a str,
    interface: &'a str,
) -> Result<Proxy<'a>, VaultError> {
    Proxy::new(connection, BUS, path, interface).map_err(classify)
}

fn proxy_at(
    connection: &Connection,
    path: OwnedObjectPath,
    interface: &'static str,
) -> Result<Proxy<'static>, VaultError> {
    Proxy::new(connection, BUS, path, interface).map_err(classify)
}

fn attributes<'a>(service: &'a str, slot: &'a str) -> Attributes<'a> {
    HashMap::from([
        ("application", "Kinige"),
        ("service", service),
        ("slot", slot),
    ])
}

fn find(
    service: &Proxy<'_>,
    attributes: &Attributes<'_>,
) -> Result<Option<OwnedObjectPath>, VaultError> {
    let (mut accessible, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) = service
        .call("SearchItems", &(attributes,))
        .map_err(classify)?;
    if !locked.is_empty() {
        return Err(VaultError::Denied);
    }
    if accessible.len() > 1 {
        return Err(VaultError::Corrupt);
    }
    Ok(accessible.pop())
}

fn open_session<'a>(
    connection: &'a Connection,
    service: &Proxy<'_>,
) -> Result<SessionGuard<'a>, VaultError> {
    let (_output, path): (OwnedValue, OwnedObjectPath) = service
        .call("OpenSession", &("plain", Value::new("")))
        .map_err(classify)?;
    if path.as_str() == "/" {
        return Err(VaultError::Unavailable);
    }
    Ok(SessionGuard { connection, path })
}

fn classify(error: zbus::Error) -> VaultError {
    use zbus::{Error, fdo};
    match error {
        Error::MethodError(name, ..) => match name.as_str() {
            "org.freedesktop.DBus.Error.ServiceUnknown"
            | "org.freedesktop.DBus.Error.NameHasNoOwner" => VaultError::Unsupported,
            "org.freedesktop.DBus.Error.AccessDenied" | "org.freedesktop.Secret.Error.IsLocked" => {
                VaultError::Denied
            }
            _ => VaultError::Unavailable,
        },
        Error::FDO(error) => match *error {
            fdo::Error::ServiceUnknown(_) | fdo::Error::NameHasNoOwner(_) => {
                VaultError::Unsupported
            }
            fdo::Error::AccessDenied(_) => VaultError::Denied,
            _ => VaultError::Unavailable,
        },
        Error::Address(_) => VaultError::Unsupported,
        Error::InputOutput(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            VaultError::Unsupported
        }
        Error::InputOutput(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            VaultError::Denied
        }
        _ => VaultError::Unavailable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusal_is_distinct_from_a_missing_service() {
        fn failure(error: zbus::fdo::Error) -> zbus::Error {
            zbus::Error::FDO(Box::new(error))
        }
        assert!(matches!(
            classify(failure(zbus::fdo::Error::ServiceUnknown(String::new()))),
            VaultError::Unsupported
        ));
        assert!(matches!(
            classify(failure(zbus::fdo::Error::AccessDenied(String::new()))),
            VaultError::Denied
        ));
        assert!(matches!(
            classify(failure(zbus::fdo::Error::Failed(String::new()))),
            VaultError::Unavailable
        ));
    }
}
