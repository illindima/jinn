//! Hefest editor core: documents with encoding/line-ending preservation, multi-cursor
//! selections, an undo tree, rope search, incremental tree-sitter highlighting, and the
//! editor command layer (default and vim keymaps).

pub mod change;
pub mod document;
pub mod editor;
pub mod graphemes;
pub mod history;
pub mod mouse;
pub mod search;
pub mod selection;
pub mod symbols;
pub mod syntax;
pub mod text;
pub mod vim;

pub use change::{Change, ChangeSet};
pub use document::{DiskChange, DocId, Document, Indent};
pub use editor::{Clipboard, Editor, MemoryClipboard, Outcome, Prompt, PromptKind, Yank};
pub use mouse::MouseAction;
pub use selection::{Range, Selection};
pub use syntax::{Hl, Lang, SyntaxWorker};
pub use text::{Encoding, LineEnding};
