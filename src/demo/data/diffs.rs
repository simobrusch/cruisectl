//! The patches of the pull requests, as GitHub sends them.

pub(super) const AUDIT: &str = "\
@@ -12,3 +12,8 @@ pub fn routes() -> Router {
     Router::new()
         .route(\"/invoices\", get(list_invoices))
+        .route(\"/invoices/{id}/audit\", get(audit_log))
 }
+
+async fn audit_log(Path(id): Path<InvoiceId>, admin: Admin) -> Result<Json<Vec<Entry>>> {
+    Ok(Json(admin.store.audit_entries(id).await?))
+}
";

pub(super) const EXPORT: &str = "\
@@ -51,5 +51,5 @@ fn write_header(out: &mut Writer) -> Result<()> {
     let header = [
-        \"customer\",
+        \"customer_ref\",
         \"amount\",
         \"currency\",
     ];
";

pub(super) const EXPORT_TEST: &str = "\
@@ -12,3 +12,3 @@ fn the_header_of_the_export_names_every_column_like_the_api() {
     let header = export_header();
-    assert_eq!(header[0], \"customer\");
+    assert_eq!(header[0], \"customer_ref\");
 }
";

pub(super) const RETRY: &str = "\
@@ -38,3 +38,10 @@ impl Sender {
     async fn deliver(&self, hook: Hook) -> Result<()> {
-        self.send(&hook).await
+        for attempt in 0..self.max_retries {
+            if self.send(&hook).await.is_ok() {
+                return Ok(());
+            }
+            sleep(self.backoff(attempt)).await;
+        }
+        self.alerts.raise(Alert::WebhookFailed(hook.id)).await;
+        Err(Error::RetriesExhausted)
     }
";

pub(super) const RETRY_TEST: &str = "\
@@ -38 +38,8 @@ mod support;
 use support::{hook, sender, FlakyServer};
+
+#[tokio::test]
+async fn a_failed_webhook_is_sent_again() {
+    let server = FlakyServer::failing(2);
+    sender(&server).deliver(hook()).await.expect(\"delivered\");
+    assert_eq!(server.calls(), 3);
+}
";

pub(super) const SHARED_CONFIG: &str = "\
@@ -4 +4,2 @@ [http]
-timeout_seconds = 10
+timeout_seconds = 30
+max_retries = 5
";

pub(super) const DATE: &str = "\
@@ -21,3 +21,3 @@ pub fn parse_date(text: &str, zone: &TimeZone) -> Result<Timestamp> {
     let local: DateTime = text.parse()?;
-    Ok(local.to_timestamp(zone.offset_now())?)
+    Ok(local.to_zoned(zone.clone())?.timestamp())
 }
";

pub(super) const TOKEN: &str = "\
@@ -63,3 +63,6 @@ impl TokenStore {
     async fn refresh(&self) -> Result<Token> {
-        self.client.renew().await
+        let new = self.client.renew().await?;
+        *self.token.write() = new.clone();
+        let _ = self.save(&new).await;
+        Ok(new)
     }
";
