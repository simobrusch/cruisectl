//! The two halves of the client: one that only reads, and one that can change
//! things.

use std::ops::Range;
use std::sync::Arc;

use jiff::Timestamp;
use reqwest::Method;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::time::Instant;

use super::budget::{Api, Pace};
use super::client::{Answer, Client, Fresh};
use super::error::Failed;
use super::found::Found;
use super::logs::LogPart;
use crate::domain::Person;

/// Reads from GitHub and has no way to change anything there. Whatever only looks
/// gets this one.
#[derive(Clone, Debug)]
pub struct Reader(Client);

impl Reader {
    pub fn new(client: Client) -> Self {
        Self(client)
    }

    /// See [`Client::for_user`].
    #[must_use]
    pub fn for_user(&self) -> Self {
        Self(self.0.for_user())
    }

    /// See [`Client::until`].
    #[must_use]
    pub fn until(&self, end: Instant) -> Self {
        Self(self.0.until(end))
    }

    /// See [`Client::me`].
    pub fn me(&self) -> &Person {
        self.0.me()
    }

    /// See [`Client::pace`].
    pub fn pace(&self, api: Api) -> Pace {
        self.0.pace(api)
    }

    /// See [`Client::now`].
    pub async fn now(&self) -> Option<Timestamp> {
        self.0.now().await
    }

    /// See [`Client::try_login_again`].
    pub fn try_login_again(&self) {
        self.0.try_login_again();
    }

    /// See [`Client::get`].
    pub async fn get<T: DeserializeOwned + Send + Sync + 'static>(
        &self,
        parts: &[&str],
        query: &[(&str, &str)],
    ) -> Result<Fresh<T>, Failed> {
        self.0.get(parts, query).await
    }

    /// See [`Client::pages`].
    pub async fn pages<T: DeserializeOwned + Send + 'static>(
        &self,
        parts: &[&str],
        query: &[(&str, &str)],
        most: usize,
    ) -> Result<Found<Vec<T>>, Failed> {
        self.0.pages(parts, query, most).await
    }

    /// See [`Client::kept`].
    pub fn kept<T: Send + Sync + 'static>(&self, parts: &[&str], mark: &str) -> Option<Arc<T>> {
        self.0.kept(parts, mark)
    }

    /// See [`Client::keep`].
    pub fn keep<T: Send + Sync + 'static>(
        &self,
        parts: &[&str],
        mark: &str,
        made: Arc<T>,
        size: usize,
    ) {
        self.0.keep(parts, mark, made, size);
    }

    /// See [`Client::ask`].
    pub async fn ask<T: DeserializeOwned + Send + 'static>(
        &self,
        query: &'static str,
        variables: Value,
    ) -> Result<Found<T>, Failed> {
        self.0.ask(query, variables).await
    }

    /// See [`Client::log`].
    pub async fn log(&self, parts: &[&str], range: Option<Range<u64>>) -> Result<LogPart, Failed> {
        self.0.log(parts, range).await
    }
}

/// Changes things in the name of one person, and nobody else's.
#[derive(Debug)]
pub struct Hands<'a> {
    client: &'a Client,
    me: &'a str,
}

impl<'a> Hands<'a> {
    pub fn new(client: &'a Client, me: &'a str) -> Self {
        Self { client, me }
    }

    /// For what has to be read right before a change. The user waits for it.
    pub fn reader(&self) -> Reader {
        Reader::new(self.client.for_user())
    }

    /// See [`Client::send`].
    pub async fn send(
        &self,
        method: Method,
        parts: &[&str],
        body: &Value,
    ) -> Result<Answer, Failed> {
        self.client.send(self.me, method, parts, body).await
    }

    /// See [`Client::send_or`].
    pub async fn send_or(
        &self,
        method: Method,
        parts: &[&str],
        body: &Value,
        is_answer: fn(u16, &Value) -> bool,
        latest: Instant,
    ) -> Result<Answer, Failed> {
        let sending = self
            .client
            .send_or(self.me, method, parts, body, is_answer, latest);
        sending.await
    }

    /// See [`Client::send_until`].
    pub async fn send_until(
        &self,
        latest: Instant,
        method: Method,
        parts: &[&str],
        body: &Value,
    ) -> Result<Answer, Failed> {
        let sending = self
            .client
            .send_until(Some(latest), self.me, method, parts, body);
        sending.await
    }

    /// See [`Client::change`].
    pub async fn change_until(
        &self,
        latest: Instant,
        mutation: &'static str,
        variables: Value,
    ) -> Result<Found<Value>, Failed> {
        let sending = self
            .client
            .change(Some(latest), self.me, mutation, variables);
        sending.await
    }
}
