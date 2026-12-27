//! Typed coordinator operations. Only typed identifiers enter URL paths.
use super::*;
use meshdrive_core::{ChunkGenerationId, FileId, NodeId, UploadId};
use meshdrive_protocol::{recovery::*, *};

fn valid(condition: bool) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(Error::Malformed)
    }
}
pub(super) fn filename(s: &str) -> Result<()> {
    if s.is_empty()
        || s.len() > 255
        || matches!(s, "." | "..")
        || s.contains(['/', '\\'])
        || s.chars()
            .any(|c| c.is_control() || matches!(c,'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
    {
        return Err(Error::Invalid);
    }
    Ok(())
}
pub(super) fn committed(file: &FileMetadata) -> Result<()> {
    valid(
        file.state == "COMMITTED"
            && file.deleted_at.is_none()
            && ReplicationFactor::new(file.effective_replication_factor).is_ok()
            && (65536..=67108864).contains(&file.chunk_size_bytes)
            && file.chunk_count == file.size_bytes.as_u64().div_ceil(file.chunk_size_bytes),
    )
}
fn job(j: &Job) -> Result<()> {
    valid(
        j.job_id > 0
            && j.attempts >= 0
            && j.generation_id.parse::<ChunkGenerationId>().is_ok()
            && matches!(
                j.state.as_str(),
                "PENDING" | "RUNNING" | "RETRY_WAIT" | "BLOCKED" | "COMPLETED" | "CANCELLED"
            ),
    )
}
impl Client {
    fn page(&self, path: &str, limit: u32, offset: u32) -> Result<RequestBuilder> {
        if !(1..=200).contains(&limit) {
            return Err(Error::Invalid);
        }
        Ok(self
            .request(Method::GET, path)
            .query(&[("limit", limit), ("offset", offset)])
            .timeout(self.timeout))
    }
    /// Fetch a single bounded page, optionally filtering by coordinator search.
    pub async fn files(
        &self,
        limit: u32,
        offset: u32,
        search: Option<&str>,
    ) -> Result<FileListResponse> {
        let mut req = self.page("files", limit, offset)?;
        if let Some(s) = search {
            if s.is_empty() || s.len() > 255 {
                return Err(Error::Invalid);
            }
            req = req.query(&[("search", s)]);
        }
        let r: FileListResponse = json(req, 200, false).await?;
        valid((limit, offset) == (r.limit, r.offset) && r.files.len() <= limit as usize)?;
        for file in &r.files {
            committed(file)?;
        }
        Ok(r)
    }
    /// Fetch file and bounded manifest summary.
    pub async fn inspect(&self, id: FileId) -> Result<FileInspectResponse> {
        let r: FileInspectResponse = self.get(&format!("files/{id}")).await?;
        valid(r.file.file_id == id)?;
        if r.file.state == "DELETED" {
            valid(r.file.deleted_at.is_some())?;
        } else {
            committed(&r.file)?;
        }
        let count = r.manifest_entries.len() as u64;
        valid(count <= r.file.chunk_count && r.manifest_truncated == (count < r.file.chunk_count))?;
        let mut offset = 0u64;
        for (index, entry) in r.manifest_entries.iter().enumerate() {
            let len = entry.plaintext_length.as_u64();
            valid(
                entry.chunk_index == index as u64
                    && entry.plaintext_offset.as_u64() == offset
                    && len > 0
                    && len <= r.file.chunk_size_bytes,
            )?;
            offset = offset.checked_add(len).ok_or(Error::Malformed)?;
        }
        valid(if r.manifest_truncated {
            offset < r.file.size_bytes.as_u64()
        } else {
            offset == r.file.size_bytes.as_u64()
        })?;
        Ok(r)
    }
    /// Request full verification. Inspect status and replica deficits separately.
    pub async fn verify(&self, id: FileId) -> Result<VerifyFileResponse> {
        let r: VerifyFileResponse = json(
            self.request(Method::POST, &format!("files/{id}/verify"))
                .timeout(self.timeout),
            200,
            false,
        )
        .await?;
        valid(
            r.file_id == id
                && r.verified_chunks <= r.total_chunks
                && r.replicas.verified <= r.replicas.confirmed
                && r.replicas.below_requirement <= r.total_chunks
                && (r.status != VerificationStatus::Valid
                    || r.verified_chunks == r.total_chunks
                        && ReplicationFactor::new(r.replicas.required).is_ok()),
        )?;
        Ok(r)
    }
    /// Change a logical filename.
    pub async fn rename(&self, id: FileId, name: &str) -> Result<FileMetadata> {
        filename(name)?;
        let r: FileMetadata = json(
            self.request(Method::PATCH, &format!("files/{id}"))
                .json(&RenameFileRequest {
                    name: name.to_owned(),
                })
                .timeout(self.timeout),
            200,
            true,
        )
        .await?;
        valid(r.file_id == id && r.name == name)
            .and_then(|_| committed(&r))
            .map_err(uncertainty)?;
        Ok(r)
    }
    /// Remove the logical reference. Does not reclaim physical storage.
    pub async fn delete(&self, id: FileId) -> Result<FileMetadata> {
        let r: FileMetadata = json(
            self.request(Method::DELETE, &format!("files/{id}"))
                .timeout(self.timeout),
            200,
            true,
        )
        .await?;
        valid(r.file_id == id && r.state == "DELETED" && r.deleted_at.is_some())
            .map_err(uncertainty)?;
        Ok(r)
    }
    /// Point-in-time cluster observations.
    pub async fn cluster(&self) -> Result<ClusterSummaryResponse> {
        let r: ClusterSummaryResponse = self.get("cluster").await?;
        valid(
            r.storage_mode == "remote_cluster"
                && r.eligible_nodes <= r.total_nodes
                && r.unavailable_nodes <= r.total_nodes
                && ReplicationFactor::new(r.effective_replication_factor).is_ok(),
        )?;
        Ok(r)
    }
    /// User-visible uploads only.
    pub async fn transfers(&self, limit: u32, offset: u32) -> Result<TransferListResponse> {
        let mut r: TransferListResponse =
            json(self.page("transfers", limit, offset)?, 200, false).await?;
        valid((limit, offset) == (r.limit, r.offset) && r.transfers.len() <= limit as usize)?;
        for t in &mut r.transfers {
            t.error_message = None;
        }
        Ok(r)
    }
    /// Inspect one user upload, suppressing free-form diagnostics.
    pub async fn transfer(&self, id: UploadId) -> Result<UploadStatus> {
        let mut r: UploadStatus = self.get(&format!("transfers/{id}")).await?;
        valid(r.upload_id == id)?;
        r.error_message = None;
        Ok(r)
    }
    /// Page registered nodes.
    pub async fn nodes(&self, limit: u32, offset: u32) -> Result<NodeListResponse> {
        let r: NodeListResponse = json(self.page("nodes", limit, offset)?, 200, false).await?;
        valid((limit, offset) == (r.limit, r.offset) && r.nodes.len() <= limit as usize)?;
        Ok(r)
    }
    /// Inspect a registered node through the coordinator.
    pub async fn node(&self, id: NodeId) -> Result<NodeSummary> {
        let r: NodeSummary = self.get(&format!("nodes/{id}")).await?;
        valid(r.node_id == id)?;
        Ok(r)
    }
    /// Request enrollment with an existing coordinator-side credential reference.
    pub async fn register(&self, input: &EnrollNodeRequest) -> Result<NodeSummary> {
        endpoint(&input.endpoint_url)?;
        let r: NodeSummary = json(
            self.request(Method::POST, "nodes")
                .json(input)
                .timeout(self.timeout),
            201,
            true,
        )
        .await?;
        valid(r.node_id == input.expected_node_id).map_err(uncertainty)?;
        Ok(r)
    }
    async fn drain(
        &self,
        id: NodeId,
        method: Method,
        action: &str,
        expected: Option<&str>,
    ) -> Result<Drain> {
        let r: Drain = json(
            self.request(method, &format!("nodes/{id}/{action}"))
                .timeout(self.timeout),
            200,
            expected.is_some(),
        )
        .await?;
        if expected.is_some_and(|s| s != r.intent) {
            return Err(Error::Unknown);
        }
        valid(
            matches!(r.intent.as_str(), "ACTIVE" | "DRAINING" | "RETIRED")
                && r.remaining >= 0
                && r.outstanding >= 0
                && r.capacity_blocked >= 0
                && r.blocked >= r.capacity_blocked
                && r.affected >= r.blocked
                && (!r.safe_to_retire
                    || r.intent == "DRAINING" && r.remaining == 0 && r.outstanding == 0),
        )
        .map_err(|e| {
            if expected.is_some() {
                uncertainty(e)
            } else {
                e
            }
        })?;
        Ok(r)
    }
    /// Request evacuation, without waiting for completion.
    pub async fn start_drain(&self, id: NodeId) -> Result<Drain> {
        self.drain(id, Method::POST, "drain", Some("DRAINING"))
            .await
    }
    /// Inspect retirement gates.
    pub async fn drain_status(&self, id: NodeId) -> Result<Drain> {
        self.drain(id, Method::GET, "drain", None).await
    }
    /// Return a draining node to active intent.
    pub async fn cancel_drain(&self, id: NodeId) -> Result<Drain> {
        self.drain(id, Method::DELETE, "drain", Some("ACTIVE"))
            .await
    }
    /// Coordinator rechecks retirement conditions transactionally.
    pub async fn retire(&self, id: NodeId) -> Result<Drain> {
        self.drain(id, Method::POST, "retire", Some("RETIRED"))
            .await
    }
    fn cursor(&self, path: &str, after: i64, limit: u32) -> Result<RequestBuilder> {
        if after < 0 || !(1..=100).contains(&limit) {
            return Err(Error::Invalid);
        }
        Ok(self
            .request(Method::GET, path)
            .query(&[("after", after), ("limit", i64::from(limit))])
            .timeout(self.timeout))
    }
    /// Inspect a bounded repair history page.
    pub async fn repairs(&self, after: i64, limit: u32, state: Option<&str>) -> Result<Vec<Job>> {
        let mut req = self.cursor("repairs", after, limit)?;
        if let Some(s) = state {
            if !matches!(
                s,
                "PENDING" | "RUNNING" | "RETRY_WAIT" | "BLOCKED" | "COMPLETED" | "CANCELLED"
            ) {
                return Err(Error::Invalid);
            }
            req = req.query(&[("state", s)]);
        }
        let jobs: Vec<Job> = json(req, 200, false).await?;
        valid(jobs.len() <= limit as usize)?;
        let mut prev = after;
        for j in &jobs {
            job(j)?;
            valid(j.job_id > prev && state.is_none_or(|s| s == j.state))?;
            prev = j.job_id
        }
        Ok(jobs)
    }
    /// Get job and most recent attempt identities.
    pub async fn repair(&self, id: i64) -> Result<JobDetail> {
        if id <= 0 {
            return Err(Error::Invalid);
        }
        let r: JobDetail = self.get(&format!("repairs/{id}")).await?;
        job(&r.job)?;
        valid(r.job.job_id == id)?;
        Ok(r)
    }
    /// Observe potential orphans. The classification does not authorize removal.
    pub async fn orphans(&self, after: i64, limit: u32) -> Result<Vec<Candidate>> {
        let rows: Vec<Candidate> = json(self.cursor("orphans", after, limit)?, 200, false).await?;
        valid(
            rows.len() <= limit as usize
                && rows.iter().all(|r| {
                    r.cursor > after
                        && r.generation_id.parse::<ChunkGenerationId>().is_ok()
                        && r.node_id.parse::<NodeId>().is_ok()
                }),
        )?;
        Ok(rows)
    }
    async fn report(&self, id: ChunkGenerationId, method: Method) -> Result<Report> {
        let write = method == Method::POST;
        let r: Report = json(
            self.request(method, &format!("generations/{id}/protection"))
                .timeout(self.timeout),
            200,
            write,
        )
        .await?;
        valid(
            r.generation_id == id.to_string()
                && (0..=5).contains(&r.rf)
                && [
                    r.verified,
                    r.readable,
                    r.available,
                    r.receipts,
                    r.invalid,
                    r.bad,
                    r.unknown,
                    r.draining,
                    r.structural,
                    r.prolonged,
                ]
                .into_iter()
                .all(|n| n >= 0),
        )?;
        Ok(r)
    }
    /// Read generation health.
    pub async fn protection(&self, id: ChunkGenerationId) -> Result<Report> {
        self.report(id, Method::GET).await
    }
    /// Request coordinator evaluation and scrub scheduling.
    pub async fn evaluate(&self, id: ChunkGenerationId) -> Result<Report> {
        self.report(id, Method::POST).await
    }
}
