## Search

### `search_query`

Full-text search across messages. Supports advanced syntax parsed by `parse_advanced_search_syntax`. Returns ranked results with highlight spans.

| | |
|---|---|
| **Command** | `search_query` |
| **Sync/Async** | sync |
| **Parameters** | `SearchQueryRequestDto` |
| **Returns** | `Result<SearchResultDto[], string>` |

```typescript
interface SearchQueryRequestDto {
  query: string;           // advanced syntax (see operators below)
  limit: number;
  offset: number;
  account_id?: string;     // scope to specific account
  folder_id?: string;      // scope to specific folder
  sort?: string;           // "relevance" | "created_desc" | "created_asc" (default: "relevance")
  created_after?: string;  // ISO date string filter (local created_at)
  created_before?: string;
}

interface SearchResultDto {
  message: MessageEnvelopeDto;
  rank: number;                              // relevance score
  hit_fields: string[];                      // which fields matched (e.g. ["subject", "snippet"])
  subject_highlight: SearchHighlightSpanDto[];
  snippet_highlight: SearchHighlightSpanDto[];
}

interface SearchHighlightSpanDto {
  text: string;
  highlighted: boolean;  // true if this span matched the query
}
```

**Query operators** (`parse_advanced_search_syntax`): `from:` / `to:` / `subject:` / `filename:` / `has:attachment` / `is:unread|read|flagged|starred` / `after:` / `before:` / `newer_than:` / `older_than:` / `"phrase"` / `OR` / `-term` / `-from:`. Date filters use local `date_epoch` (not full RFC Date). `to:`/`filename:` depend on FTS index coverage.

```typescript
const results = await invoke<SearchResultDto[]>("search_query", {
  request: {
    query: "invoice from:billing@example.com is:unread newer_than:30d",
    limit: 20,
    offset: 0,
    sort: "relevance",
  },
});
```

---
