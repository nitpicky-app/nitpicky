-- The feedback database (Cloudflare D1). One row per suggestion a user shared (accepted or rejected, with sharing on) or reported by hand,
-- and one per problem a user typed and sent.
-- No account, name, IP address or page address is stored. Private: the apps promise reports are used only to test and train Nitpicky.
CREATE TABLE IF NOT EXISTS reports (
  id INTEGER PRIMARY KEY,
  at TEXT NOT NULL,          -- when it arrived (UTC, ISO 8601)
  sentence TEXT NOT NULL,    -- the sentence as written, emails, links, @handles and numbers masked by the app
  original TEXT NOT NULL,    -- the words the suggestion would replace
  suggestion TEXT NOT NULL,  -- what Nitpicky suggested
  outcome TEXT NOT NULL,     -- accepted | rejected | edited | reported (the writer pressed Send on it)
  edited TEXT,               -- what the writer typed instead (edited), or what it should say (reported, optional)
  rule TEXT,                 -- the rule id, if a rule made it
  model TEXT NOT NULL,       -- light, standard, thorough, 12b...
  source TEXT NOT NULL,      -- extension | desktop
  version TEXT NOT NULL      -- the app's version
);

-- "Report a problem": what the writer typed, masked the same way.
CREATE TABLE IF NOT EXISTS problems (
  id INTEGER PRIMARY KEY,
  at TEXT NOT NULL,
  problem TEXT NOT NULL,
  model TEXT NOT NULL,
  source TEXT NOT NULL,      -- extension | desktop
  version TEXT NOT NULL
);

-- The hourly cap per sender: a salted hash of the sender's address that changes every day, kept for a day.
CREATE TABLE IF NOT EXISTS senders (
  hash TEXT NOT NULL,
  hour INTEGER NOT NULL,     -- hours since 1970
  n INTEGER NOT NULL,
  PRIMARY KEY (hash, hour)
);
