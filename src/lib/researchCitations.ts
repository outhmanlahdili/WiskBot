export interface CitationSourceRef {
  url: string;
  visited: boolean;
}

export interface PendingCitationValidation {
  streamId: string;
  messageId: string;
  content: string;
  sources: CitationSourceRef[];
}

interface StreamCitationEntry {
  sources?: CitationSourceRef[];
  done?: {
    messageId: string | null;
    content: string;
    cancelled: boolean;
  };
  terminal?: "cancelled" | "error" | "validated";
}

const DEFAULT_MAX_ENTRIES = 64;

/**
 * Coordinates research citation validation so it runs at most once per stream
 * regardless of whether `sendChatMessage` acknowledgement (`registerSources`)
 * or `chat-stream-done` (`recordDone`) arrives first.
 */
export class ResearchCitationCoordinator {
  private readonly entries = new Map<string, StreamCitationEntry>();
  private readonly maxEntries: number;

  constructor(maxEntries: number = DEFAULT_MAX_ENTRIES) {
    this.maxEntries = Math.max(1, maxEntries);
  }

  private getOrCreate(streamId: string): StreamCitationEntry {
    let entry = this.entries.get(streamId);
    if (entry) {
      // Refresh insertion order for FIFO eviction of oldest entries.
      this.entries.delete(streamId);
      this.entries.set(streamId, entry);
      return entry;
    }
    entry = {};
    this.entries.set(streamId, entry);
    this.evictOldest();
    return entry;
  }

  private evictOldest(): void {
    while (this.entries.size > this.maxEntries) {
      const oldestKey = this.entries.keys().next().value;
      if (oldestKey === undefined) break;
      this.entries.delete(oldestKey);
    }
  }

  registerSources(
    streamId: string,
    sources: CitationSourceRef[],
  ): PendingCitationValidation | null {
    if (!streamId || sources.length === 0) return null;
    const entry = this.getOrCreate(streamId);
    if (entry.terminal) {
      this.entries.delete(streamId);
      return null;
    }
    entry.sources = sources.slice();
    return this.tryFinalize(streamId, entry);
  }

  recordDone(
    streamId: string,
    messageId: string | null,
    content: string,
    cancelled: boolean,
  ): PendingCitationValidation | null {
    if (!streamId) return null;
    const entry = this.getOrCreate(streamId);
    if (entry.terminal) {
      if (entry.sources) {
        this.entries.delete(streamId);
      }
      return null;
    }
    if (cancelled || !messageId) {
      if (entry.sources) {
        this.entries.delete(streamId);
      } else {
        entry.terminal = "cancelled";
      }
      return null;
    }
    entry.done = { messageId, content, cancelled: false };
    return this.tryFinalize(streamId, entry);
  }

  recordError(streamId: string): void {
    if (!streamId) return;
    const entry = this.getOrCreate(streamId);
    if (entry.sources || entry.terminal) {
      this.entries.delete(streamId);
    } else {
      entry.terminal = "error";
    }
  }

  private tryFinalize(
    streamId: string,
    entry: StreamCitationEntry,
  ): PendingCitationValidation | null {
    if (!entry.sources || !entry.done) return null;
    const job: PendingCitationValidation = {
      streamId,
      messageId: entry.done.messageId!,
      content: entry.done.content,
      sources: entry.sources,
    };
    // Keep lightweight terminal tombstone (without payloads) so duplicate events never re-validate.
    this.entries.delete(streamId);
    this.entries.set(streamId, { terminal: "validated" });
    this.evictOldest();
    return job;
  }

  get size(): number {
    return this.entries.size;
  }
}
