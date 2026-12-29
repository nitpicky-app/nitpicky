# Feedback service

Where the apps' reports go: a Cloudflare Worker (`src/worker.js`) that stores them in a D1 database (`schema.sql`). Three kinds, all sent only
by the user's choice: with "Share suggestions" on, one per accepted or rejected suggestion; a suggestion the user reports as wrong ("Report as
wrong" on its card, with what it should say if they type it); and a problem typed into "Report a problem". A suggestion report holds the
sentence, the suggestion, the outcome, the rule, the model, extension or desktop, and the version; a problem holds the text, the model, the app
and the version. Emails, links, @handles and numbers are masked in all of them. Junk is refused field by field (`src/report.js`). The sender's
address is never stored: a hash of it, salted with a secret and the day, counts reports per hour (200 at most; an IPv6 address counts as its
/64, one home's whole range), and the counts are dropped after a day (the clean-up runs every hour, so none is kept past about 25 hours).
Reports are kept private: they are used to fix, test and train Nitpicky, and only totals are published. Never publish the sentences: the
masking does not cover people's names.

- Test: `npm test` (the Worker against SQLite), or `npx wrangler dev --local` after
  `npx wrangler d1 execute nitpicky-feedback --local --file schema.sql` (with `SALT=...` in `.dev.vars`).
- Deploy once: `npx wrangler login`, `npx wrangler d1 create nitpicky-feedback` (put its id in `wrangler.toml`),
  `npx wrangler d1 execute nitpicky-feedback --remote --file schema.sql`, `npx wrangler secret put SALT` (a long random string),
  then `npm run deploy`. Free plan: 100,000 requests a day, 5 GB.
- Read the reports: `npm run export` writes `feedback.csv` and `feedback-problems.csv`. After a change to `schema.sql`, run its
  `d1 execute ... --remote --file schema.sql` line again (it only adds what is missing).
