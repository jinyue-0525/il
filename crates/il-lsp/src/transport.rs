use crate::{Inner, NotReady, Session, Unsupported, messages, protocol};
use anyhow::{Result, bail};
use lsp_server::{ErrorCode, Message, Notification, Request, RequestId, Response};
use lsp_types::notification::{self as note, Notification as _};
use lsp_types::request::{self as req, Request as _};
use serde_json::{Value, json};
use std::sync::Weak;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout};
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;

const LENGTH: &str = "Content-Length";
const QUERY_TIMEOUT: Duration = Duration::from_secs(90);

struct Pending<'a> {
    session: &'a Session,
    id: RequestId,
}

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        // A resolved response has already removed its entry. Only dropped futures need cancellation.
        if self.session.0.pending.lock().remove(&self.id).is_some() {
            let _ = self
                .session
                .notify(note::Cancel::METHOD, json!({ "id": self.id }));
        }
    }
}

impl Session {
    pub(crate) fn send(&self, message: impl Into<Message>) -> Result<()> {
        self.0
            .outbox
            .send(message.into())
            .map_err(|_| NotReady(messages::SERVER_EXITED.into()))?;
        Ok(())
    }

    pub(crate) fn notify(&self, method: &str, params: Value) -> Result<()> {
        self.send(Notification {
            method: method.into(),
            params,
        })
    }

    pub async fn request(&self, method: &str, mut params: Value) -> Result<Value> {
        let shutdown = method == req::Shutdown::METHOD;
        if !shutdown {
            self.check_state()?;
        }
        if self
            .0
            .launch
            .exclude_methods
            .iter()
            .any(|excluded| excluded == method)
        {
            bail!(Unsupported(method.into()));
        }
        self.translate(&mut params, true)?;
        let id = RequestId::from(self.0.next_id.fetch_add(1, Ordering::Relaxed));
        let (tx, rx) = oneshot::channel();
        self.0.pending.lock().insert(id.clone(), tx);
        let _pending = Pending {
            session: self,
            id: id.clone(),
        };
        self.send(Request {
            id,
            method: method.into(),
            params,
        })?;
        let response = timeout(QUERY_TIMEOUT, rx)
            .await
            .map_err(|_| NotReady(format!("{method} {}", messages::TIMEOUT)))?;
        if !shutdown {
            self.check_state()?;
        }
        let response = response?;
        if let Some(error) = response.error {
            if error.code == ErrorCode::MethodNotFound as i32 {
                bail!(Unsupported(method.into()));
            }
            if error.code == ErrorCode::ServerNotInitialized as i32 {
                bail!(NotReady(error.message));
            }
            bail!(error.message);
        }
        let mut result = response.result.unwrap_or_default();
        self.translate(&mut result, false)?;
        Ok(result)
    }

    fn answer(&self, method: &str, params: Value) -> Result<Option<Value>> {
        let launch = &self.0.launch;
        let result = match method {
            req::WorkspaceFoldersRequest::METHOD => self.0.folders.clone(),
            req::WorkspaceConfiguration::METHOD => {
                protocol::configuration(&launch.settings, params)?
            }
            req::ApplyWorkspaceEdit::METHOD => json!({ "applied": false }),
            req::ShowDocument::METHOD => json!({ "success": false }),
            req::RegisterCapability::METHOD => {
                self.0.capabilities.write().register(params, &launch.root)?;
                if self.pyright_pull() && self.supports(crate::Feature::Check) {
                    self.imported();
                }
                Value::Null
            }
            req::UnregisterCapability::METHOD => {
                self.0.capabilities.write().unregister(params)?;
                Value::Null
            }
            req::WorkDoneProgressCreate::METHOD
            | req::ShowMessageRequest::METHOD
            | req::WorkspaceDiagnosticRefresh::METHOD
            | req::CodeLensRefresh::METHOD
            | req::InlayHintRefreshRequest::METHOD
            | req::SemanticTokensRefresh::METHOD => Value::Null,
            _ => return Ok(None),
        };
        Ok(Some(result))
    }

    fn receive(&self, message: Message) -> Result<()> {
        match message {
            Message::Response(response) => {
                if let Some(sender) = self.0.pending.lock().remove(&response.id) {
                    let _ = sender.send(response);
                }
                Ok(())
            }
            Message::Request(Request { id, method, params }) => {
                let reply = match self.answer(&method, params) {
                    Ok(Some(value)) => Response::new_ok(id, value),
                    Ok(None) => Response::new_err(id, ErrorCode::MethodNotFound as i32, method),
                    Err(error) => {
                        Response::new_err(id, ErrorCode::InvalidParams as i32, error.to_string())
                    }
                };
                self.send(reply)
            }
            Message::Notification(note) => self.notification(&note.method, note.params),
        }
    }
}

async fn read(stdout: ChildStdout, weak: Weak<Inner>) -> Result<()> {
    let mut input = BufReader::new(stdout);
    let mut header = String::new();
    let mut body = Vec::new();
    loop {
        let mut length = None;
        loop {
            header.clear();
            if input.read_line(&mut header).await? == 0 {
                return Ok(());
            }
            if header.trim().is_empty() {
                break;
            }
            if let Some((key, value)) = header.split_once(':')
                && key.eq_ignore_ascii_case(LENGTH)
            {
                length = Some(value.trim().parse()?);
            }
        }
        body.resize(
            length.ok_or_else(|| anyhow::anyhow!(messages::MISSING_HEADER))?,
            0,
        );
        input.read_exact(&mut body).await?;
        let Some(inner) = weak.upgrade() else {
            return Ok(());
        };
        Session(inner).receive(serde_json::from_slice(&body)?)?;
    }
}

async fn write(
    mut stdin: ChildStdin,
    mut receiver: mpsc::UnboundedReceiver<Message>,
) -> Result<()> {
    let mut bytes = Vec::new();
    while let Some(message) = receiver.recv().await {
        bytes.clear();
        message.write(&mut bytes)?;
        stdin.write_all(&bytes).await?;
    }
    Ok(())
}

pub async fn serve(
    mut child: Child,
    stdin: ChildStdin,
    stdout: ChildStdout,
    receiver: mpsc::UnboundedReceiver<Message>,
    weak: Weak<Inner>,
) {
    let result = tokio::select! {
        result = read(stdout, weak.clone()) => result,
        result = write(stdin, receiver) => result,
        result = child.wait() => result.map(drop).map_err(Into::into),
    };
    let Some(inner) = weak.upgrade() else {
        return;
    };
    let status = match result {
        Ok(()) => child
            .wait()
            .await
            .map_or_else(|e| e.to_string(), |status| status.to_string()),
        Err(error) => error.to_string(),
    };
    Session(inner).exited_with(status);
}
