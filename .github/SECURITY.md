# Security

Found a way to make Nitpicky leak someone's writing, run code it shouldn't, or let a web page reach the desktop app? Please don't open a public issue. Use **Security > Report a vulnerability** on this repository's GitHub page. Only the maintainers see it.

Say which part it is in (the extension, the Windows app, its installer or the feedback service), the version, and the steps to see it. Please use made-up text in the example, not real writing.

Only the newest release gets fixes. Nitpicky is a free project run in spare time, so there is no bounty and no promised reply time.

These are the parts most worth looking at:

- **The desktop app's local server** (`desktop/app/src-tauri/src/serve.rs`): it listens on this computer only, and should answer the extension and nothing else.
- **Everything the extension puts into a page** (`extension/public/content.js`): text from the page must never be run as HTML.
- **Model downloads** (`extension/lib/downloads.ts`, `desktop/app/src-tauri/src/model_downloads.rs`): a file whose checksum doesn't match must never be used.
