# Graph Report - AiVideoEditor  (2026-12-17)

## Corpus Check
- Corpus is ~8,616 words - fits in a single context window. You may not need a graph.

## Summary
- 365 nodes · 542 edges · 27 communities (17 shown, 10 thin omitted)
- Extraction: 93% EXTRACTED · 7% INFERRED · 0% AMBIGUOUS · INFERRED: 38 edges (avg confidence: 0.84)
- Token cost: 6,900 input · 5,200 output

## Community Hubs (Navigation)
- Rust Project Data Models
- Product Spec & Feature Map
- Frontend Tauri IPC Bridge
- Rust TTS Contracts
- Rust Agent Event Models
- TypeScript Project Contracts
- Tauri App Configuration
- IPC Command & Event Types
- TypeScript Compiler Config
- Dev Dependencies
- Runtime Dependencies
- Package Metadata & Test Libs
- TypeScript TTS Contracts
- React App Entry Shell
- Vite Build Config
- NPM Scripts
- Tauri Capabilities Manifest
- Cargo Package Metadata

## God Nodes (most connected - your core abstractions)
1. `isTauriRuntime()` - 24 edges
2. `compilerOptions` - 17 edges
3. `TtsVoiceName` - 11 edges
4. `Studio AppShell (4-Zone Layout)` - 11 edges
5. `AgentChatEventKind` - 9 edges
6. `AI Desktop Agent Bridge` - 9 edges
7. `AiProviderId` - 8 edges
8. `TrackKind` - 8 edges
9. `subscribeEvent()` - 8 edges
10. `IpcEventPayloads` - 8 edges

## Surprising Connections (you probably didn't know these)
- `#root React Mount Point` --conceptually_related_to--> `Studio AppShell (4-Zone Layout)`  [INFERRED]
  index.html → tasks.md
- `AgentChatMessage` --references--> `ReferenceVideoInfo`  [EXTRACTED]
  src/types/agent.ts → src/types/project.ts
- `Vite Entry HTML` --references--> `Tailwind CSS v4`  [INFERRED]
  index.html → tasks.md
- `AgentPromptRequest` --references--> `ProjectManifest`  [EXTRACTED]
  src/types/agent.ts → src/types/project.ts
- `AgentPromptRequest` --references--> `ReferenceVideoInfo`  [EXTRACTED]
  src/types/agent.ts → src/types/project.ts

## Import Cycles
- None detected.

## Hyperedges (group relationships)
- **AI Agent Edit Loop (prompt → CLI → file edits → watcher → UI)** — tasks_agents, tasks_pty_terminal, tasks_ai_chat, tasks_agent_guide, tasks_file_watcher, tasks_editor_store [EXTRACTED 1.00]
- **Media Pipeline (probe → waveform → storyboard → export)** — tasks_media_engine, tasks_ffprobe_probe, tasks_waveforms, tasks_reference_video, tasks_ffmpeg_export, tasks_export_modal [EXTRACTED 1.00]
- **NLE Editing Flow (timeline → ops → keyframes → snap → store → preview)** — tasks_timeline, tasks_timeline_engine, tasks_keyframe_engine, tasks_magnet_snapping, tasks_editor_store, tasks_preview_compositor [EXTRACTED 1.00]

## Communities (27 total, 10 thin omitted)

### Community 0 - "Rust Project Data Models"
Cohesion: 0.05
Nodes (41): Clip, ClipTransform, EasingType, EaseIn, EaseInOut, EaseOut, Linear, Spring (+33 more)

### Community 1 - "Product Spec & Feature Map"
Cohesion: 0.07
Nodes (49): Dark Theme Shell (bg #0B0D10), #root React Mount Point, Vite Entry HTML, AGENT_GUIDE.md / CONTEXT.md Agent Context, AI Desktop Agent Bridge, AI Chat & Reference Video Input Panel, Antigravity (agy), Studio AppShell (4-Zone Layout) (+41 more)

### Community 2 - "Frontend Tauri IPC Bridge"
Cohesion: 0.10
Nodes (35): agentSendPrompt(), agentStop(), createDefaultManifest(), createProject(), defaultMockProviders(), detectAiProviders(), DialogFilter, exportVideo() (+27 more)

### Community 3 - "Rust TTS Contracts"
Cohesion: 0.10
Nodes (20): TtsApiKeyStatus, TtsKeySource, Env, None, SecretsFile, TtsModelId, Gemini38FlashLiteTts, Gemini38FlashTts (+12 more)

### Community 4 - "Rust Agent Event Models"
Cohesion: 0.11
Nodes (18): AgentChatEvent, AgentChatEventKind, Completed, Delta, Error, FileChanged, Started, Stopped (+10 more)

### Community 5 - "TypeScript Project Contracts"
Cohesion: 0.12
Nodes (19): tauriBridge, Clip, ClipTransform, DEFAULT_CLIP_TRANSFORM, EASING_TYPES, EasingType, ExportRequest, ExportStatus (+11 more)

### Community 6 - "Tauri App Configuration"
Cohesion: 0.10
Nodes (20): app, security, windows, enable, scope, build, beforeBuildCommand, beforeDevCommand (+12 more)

### Community 7 - "IPC Command & Event Types"
Cohesion: 0.16
Nodes (19): AgentChatEvent, AgentChatEventKind, AgentChatMessage, AgentPromptRequest, AgentToolActivity, AI_PROVIDER_IDS, AiProviderId, AiProviderInfo (+11 more)

### Community 8 - "TypeScript Compiler Config"
Cohesion: 0.10
Nodes (19): compilerOptions, allowImportingTsExtensions, isolatedModules, jsx, lib, module, moduleResolution, noEmit (+11 more)

### Community 9 - "Dev Dependencies"
Cohesion: 0.12
Nodes (17): devDependencies, jsdom@^26.0.0, tailwindcss@^4.0.0, @tauri-apps/cli@^2.0.0, @testing-library/user-event@^14.6.0, @types/node@^22.0.0, @types/react-dom@^19.0.0, typescript@^5.7.0 (+9 more)

### Community 10 - "Runtime Dependencies"
Cohesion: 0.13
Nodes (15): dependencies, sucrase@^3.35.0, @tauri-apps/api@^2.0.0, @tauri-apps/plugin-dialog@^2.0.0, @tauri-apps/plugin-fs@^2.0.0, @xterm/addon-fit@^0.10.0, @xterm/xterm@^5.5.0, zustand@^5.0.0 (+7 more)

### Community 11 - "Package Metadata & Test Libs"
Cohesion: 0.18
Nodes (10): @testing-library/jest-dom@^6.6.0, @testing-library/react@^16.2.0, @types/react@^19.0.0, name, private, type, version, @testing-library/jest-dom (+2 more)

### Community 12 - "TypeScript TTS Contracts"
Cohesion: 0.18
Nodes (10): TTS_MODELS, TTS_VOCAL_TAGS, TTS_VOICES, TtsApiKeyStatus, TtsKeySource, TtsModelId, TtsQuotaStatus, TtsSynthesizeRequest (+2 more)

### Community 13 - "React App Entry Shell"
Cohesion: 0.22
Nodes (7): lucide-react@^0.475.0, react@^19.0.0, react-dom@^19.0.0, lucide-react, react, react-dom, App()

### Community 14 - "Vite Build Config"
Cohesion: 0.29
Nodes (6): @tailwindcss/vite@^4.0.0, @vitejs/plugin-react@^4.3.4, vitest@^3.0.0, @tailwindcss/vite, @vitejs/plugin-react, vitest

### Community 15 - "NPM Scripts"
Cohesion: 0.33
Nodes (6): scripts, build, dev, preview, tauri, test

### Community 16 - "Tauri Capabilities Manifest"
Cohesion: 0.33
Nodes (5): description, identifier, permissions, $schema, windows

## Knowledge Gaps
- **55 isolated node(s):** `cutcode-studio`, `Claude`, `Codex`, `Agy`, `OpenCode` (+50 more)
  These have ≤1 connection - possible missing edges. (Counts symbols only; 153 node(s) total have ≤1 connection when file, concept and rationale nodes are included.)
- **10 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `@tauri-apps/api` connect `Runtime Dependencies` to `Frontend Tauri IPC Bridge`, `Package Metadata & Test Libs`?**
  _High betweenness centrality (0.032) - this node is a cross-community bridge._
- **What connects `cutcode-studio`, `Claude`, `Codex` to the rest of the system?**
  _55 weakly-connected nodes found - possible documentation gaps or missing edges._
- **Should `Rust Project Data Models` be split into smaller, more focused modules?**
  _Cohesion score 0.052244897959183675 - nodes in this community are weakly interconnected._
- **Why does `@tauri-apps/plugin-dialog` connect `Runtime Dependencies` to `Frontend Tauri IPC Bridge`, `Package Metadata & Test Libs`?**
  _High betweenness centrality (0.032) - this node is a cross-community bridge._
- **Should `Product Spec & Feature Map` be split into smaller, more focused modules?**
  _Cohesion score 0.06938775510204082 - nodes in this community are weakly interconnected._
- **Why does `vitest` connect `Vite Build Config` to `Package Metadata & Test Libs`, `TypeScript Project Contracts`?**
  _High betweenness centrality (0.022) - this node is a cross-community bridge._
- **Should `Frontend Tauri IPC Bridge` be split into smaller, more focused modules?**
  _Cohesion score 0.1006006006006006 - nodes in this community are weakly interconnected._