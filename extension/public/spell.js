// The spelling layer in the extension: a port of nitpicky_model/spell.py's candidates() and
// nitpicky_eval/easy_merge.py's spelling_edits(), with their data and settings from spelling.json (nitpicky_model/export_spelling.py).
// Only sure fixes are applied, as in the Python tier; lists of choices are the writer's call. Ties between candidates can order
// differently than Python (its sets have no fixed order), which only ever affects lists, never a sure fix.
// spelling.json's `flags` turn on spell.py's adopted FLAGS (none without them):
// skip (inline code, chat abbreviations, words drawn out at the end), quoted (a word alone in quotes), channel (every lexicon word
// within 2 edits, 3 from LONG_EDITS_AT letters, ranked by its `channel` error model, web counts and, with context, the main tagger's
// label probabilities), and spell_first and lower_guard, which grammar-engine.js applies. Context is ported with skip only.
// spelling.json's `sp` / `sp_browser` (spell.SP1 / spell.SP_BROWSER: "common", "vowelless", "foreign_text", "listed_caps", "real", "starts", "used", "listed"), `sp_common`,
// `sp_foreign_min` and `bf` (agree_case, keep_rerank, rerank_order, and the rerank's k, w, clamp) switch those parts on; a file without
// them has them off. The tier picks the set: the extension's is `sp_browser` (SP1 minus "common", since its MLM is the lighter one),
// globalThis.NITPICKY_TIER = "desk" picks the desktop's `sp` (the parity tests do). keep_rerank reads the main tagger on the top k
// candidates put into the sentence: edits() takes `keep(sentences, start) -> [$KEEP probability at start in each]`, editsAsync()'s may be async.
globalThis.NitpickySpell = (() => {
  const LETTERS = "abcdefghijklmnopqrstuvwxyz";
  const QUOTES = ["\"", "'", "\u201c", "\u201d", "\u2018", "\u2019"];  // easy_merge.QUOTES
  // shared/words.json (python -m nitpicky_model.export_dialect copies it here), lists of words:
  //   english          everyday words no neighbouring language writes the same way: they say a message is English (foreign)
  //   other_languages  everyday words of other languages that are no English word: two of them, a quarter of the words, and the text is not English
  //   slang            everyday online words the dictionary doesn't have: nobody who types "smol" or "rlly" means "symbol" or "ally" (added to spelling.json's chat list)
  //   filtered         words the web text the counts come from was cleaned of: each is taken as seen 400 times, so a slip of one is not turned into another word
  //   listed_off       entries of the misspelling list that are words of their own, names, or slips of something else ("eles": "else")
  //   after_letter     words one letter stands before in a term ("pvalue", "bschool"): that letter is no slip (firstLetter)
  //   short_words      the one- and two-letter words a run-together word may hold ("alot"), and not "rd" or "es"
  //   names            names everybody writes: days, months, places, languages, holidays and the big apps. The dictionary's other names are never offered as a fix
  //   names_follow     a capitalized word after these is one of `names` or like them, rarely a person
  // BEGIN words table
  const WORDS_JSON = `{"english":"i see live get go would should could just please need want know think time day today tonight who why there here been not does from about because like good was were them him yes but call tell some is the you my we to and for of it this he she have with your what are that can how did will our they his her when where im dont cant its ive their each which would than then them these those only much many every very people always never again before thanks thank year month work working little great","other_languages":"que el la los las una por para con es esta estoy muy hoy del pero como gracias gusta nada hacer donde soy je elle nous vous est sont pas les des du et avec ce cette mais au aux dans qui va suis merci soir fait che di della sono gli ci mio bene oggi ich wir das der dem ist sind nicht und ein eine mit auf heute morgen wie habe ik het een niet naar dat voor hoe zijn wij gaan voce nao uma muito eu amanha jeg det ikke hvor jag och att inte en saya tidak apa yang itu ako ang nie jest sie dobro bir hai kya nahi mujhe","slang":"fuckin fuckup shithole shitshow dipshit smartass butthole notif notifs decl decls deref derefs ptr ptrs vuln vulns impl impls ctx args param params env envs repo repos config configs init async coords coord algo algos struct structs enum enums middleware frontend backend dirs regex regexes stdout stdin localhost hostname cron diff diffs linter linters refactor refactored refactoring webhook webhooks tokenizer codegen dropdown navbar tooltip tooltips walkthrough changelog plugin plugins unmute unmuted dms dm irl ngl tbh lowkey highkey sus yeet bruh tldr eli5 ootd grwm fomo wknd wknds mtg mtgs pkt pkts rcpt rcpts brkt brkts hdr hdrs tankless overbake overbakes overbaked overbaking overmix overmixed overmixing counterpush brooming inviable lordy pleco plecos qotsa otw cringey usb cpu gpu ceo diy govt sec secs amt pto eow eod coed tues weds atm ram cod stan boi gurl coz cus mofo sis collab collabs cutie kdrama cdrama okey yeh naw alr kys hru whew hehe heh glhf wth wtaf ez broo plss wdym presh poggers def deff bday bdays wya ong broski bussin sadge monkas gow gowr gtav botw totk boutta shoulda coulda woulda soz abt sesh afk goated finna vibin vibing cringy yummers sponcon oomf genz shroom shrooms butthole hella heckin pupper smol thicc wifey purty stans mutuals gyatt fanum icks babygirl unalive unalived weeb husbando lofi rager appt yayy rlly thurs aight yall hrs soo nite tonite nopal nopales scrivening scrivener timesheet timesheets onboarding offboarding signup signups trackpad chatbot chatbots fullstack roadmap roadmaps standup standups crowdsourcing fintech edtech athleisure kombucha guac matcha boba preorder preorders autofill repost reposts subreddit subreddits upvote upvotes downvote downvotes rideshare dogsitting groupchat videocall situationship haircare telehealth photoshoot photoshoots photobomb timelapse passcode passcodes geotag esports rewatch rewatched rewatching balayage dashcam jumpstart screenshare screensharing hotfix microservice microservices serverless devops gamification rebrand rebranded rebranding tmrw tmw gtg frfr idc idgaf gf bffs prolly probs defs obvs lil bcz urs mins wks appts vid vids convo convos deets perf plzz thnx yw lmfao ig fb asf tbd tbc tbt yolo periodt boujee whatcha deadass nocap dw wdyt iirc psa oc mrw tfw mfw hwk hw msgs txt txts smthn mhm eww welp 3d airbnb airpods alexa apis bing csv dns doordash evernote faqs fitbit fortnite gitlab gmail gopro gpus https hulu icloud imac imdb ios ipads iphones jquery json linkedin macbook macbooks macos minecraft mlb numpy nypd onedrive onenote photoshop pinterest powerpoints ptsd reddit rgb roblox sdk siri snapchat spotify ssd ssds ssl uae uber ufc venmo vpn vr whatsapp xbox","filtered":"fuck fucks fucked fucking fucker fuckers motherfucker motherfuckers motherfucking shit shits shitty shitting shithead bullshit bullshitting horseshit asshole assholes ass badass dumbass jackass bitch bitches bitching bitchy bastard bastards piss pissed pissing whore whores slut sluts slutty dick dicks dickhead cock cocks pussy pussies cunt cunts tits titties boob boobs porn porno pornography pornographic sex sexy sexually sexuality sexist sexism bisexual homosexual homosexuality heterosexual transsexual asexual sexting intercourse orgasm orgasms masturbate masturbating masturbation penis penises vagina vaginas vaginal vulva clitoris testicles scrotum semen sperm nipple nipples nude nudes nudity naked topless horny erotic erotica erection incest rape raped raping rapes rapist rapists molest molested pedophile pedophilia anal butt butts suck sucks sucked sucking blowjob threesome kink kinky fetish bondage dildo dildos vibrator condom condoms panties lingerie thong stripper strippers hooker hookers prostitute prostitutes prostitution escort lesbian lesbians queer transgender breasts crap crappy damned goddamn retarded","listed_off":"frome cmo efel missen mohammedans muhammadan unplease casion aircrafts thn holliday torpedos embargos funguses villify clas blessure gya halp dum wiew larg tje eles unoperational unconfortability disparingly leibnitz cxan nestin dyas","short_words":"a i am an as at be by do go he hi if in is it me my no of oh ok on or so to up us we","after_letter":"value values score scores string strings school schools group groups flash shaped shape title titles label labels friend friends drive drives sized size sizes player players stop stops motor motors file files axis type types code codes mail mails book books phone phones line lines table tables index column columns row rows node nodes field fields plane planes section sections test tests children child count counts sort sorts shirt shirts word words commerce shop shops card cards band bands bone bones force forces spot spots means rating ratings order orders series class wave waves mode modes state states point points space spaces level levels star stars team teams game games pop bomb bombs street channel channels number numbers rank ranks width height position factor factors ring rings gram grams","names":"Monday Tuesday Wednesday Thursday Friday Saturday Sunday January February April June July August September October November December America Canada Mexico Brazil Argentina Colombia Peru Chile Venezuela Cuba Jamaica England Britain Scotland Ireland Wales France Germany Spain Italy Portugal Netherlands Belgium Switzerland Austria Poland Sweden Norway Denmark Finland Iceland Greece Hungary Romania Bulgaria Croatia Serbia Ukraine Russia Israel Palestine Jordan Lebanon Syria Iraq Iran Yemen Kuwait Qatar Bahrain Oman Egypt Morocco Tunisia Algeria Libya Sudan Somalia Ethiopia Kenya Uganda Tanzania Nigeria Ghana Zimbabwe India Pakistan Bangladesh Afghanistan Nepal China Japan Korea Taiwan Vietnam Thailand Malaysia Singapore Indonesia Philippines Cambodia Australia Europe Africa Asia Antarctica London Paris Berlin Munich Madrid Barcelona Rome Milan Venice Vienna Amsterdam Brussels Dublin Edinburgh Glasgow Manchester Liverpool Birmingham Moscow Istanbul Athens Lisbon Prague Budapest Warsaw Stockholm Copenhagen Tokyo Beijing Shanghai Bangkok Mumbai Delhi Dubai Cairo Jerusalem Sydney Melbourne Toronto Vancouver Montreal Chicago Boston Houston Dallas Seattle Philadelphia Atlanta Denver Detroit Miami Orlando Minneapolis Pittsburgh Cincinnati Hollywood Brooklyn Manhattan California Florida Texas Arizona Nevada Oregon Washington Colorado Michigan Illinois Ohio Pennsylvania Massachusetts Connecticut Virginia Carolina Tennessee Kentucky Louisiana Mississippi Alabama Arkansas Oklahoma Missouri Minnesota Wisconsin Nebraska Kansas Montana Wyoming Hawaii Alaska Maryland Delaware English Spanish French German Italian Chinese Japanese Korean Portuguese Russian Arabic American British Canadian Mexican Australian Indian African European Asian Irish Scottish Turkish Greek Dutch Swedish Norwegian Danish Finnish Brazilian Egyptian Pakistani Filipino Vietnamese Indonesian Hindi Latin Christian Christians Christianity Muslim Muslims Islam Islamic Jewish Catholic Buddhist Hindu Bible Jesus Christ Google YouTube Facebook Instagram Netflix Amazon Twitter WhatsApp Snapchat Spotify Microsoft Android Samsung PlayStation Nintendo Pokemon Minecraft Fortnite Roblox Disney Walmart Starbucks McDonald's Uber Tesla Toyota Mercedes Wikipedia Reddit iPhone iPad Christmas Halloween Thanksgiving Easter Ramadan Valentine's Shakespeare Einstein GitHub GitLab LinkedIn TikTok Pinterest Dropbox PayPal Photoshop PowerPoint Firefox Ubuntu Nvidia OpenAI ChatGPT JavaScript TypeScript WordPress Shopify Airbnb Gmail Hotmail Tumblr Telegram Kubernetes PostgreSQL MongoDB PyTorch TensorFlow Bluetooth Volkswagen Hyundai Porsche Lamborghini Ferrari Chevrolet Nissan Mitsubishi Adidas Nutella Heineken","names_follow":"in on speak speaks every until visit visited visiting"}`;
  // END words table
  const LISTS = Object.fromEntries(Object.entries(JSON.parse(WORDS_JSON)).map(([k, list]) => [k, new Set(list.split(" "))]));
  const isListed = (list, w) => LISTS[list].has(w.toLowerCase());
  const NAME_OF = new Map([...LISTS.names].map((n) => [n.toLowerCase().replaceAll("'", ""), n]));  // the names by their key

  let words = null, lower = null, counts = null, pairs = null, misspellings = null, S = null, informal = null;
  let F = {}, chat = new Set(), channel = null, lexicon = null, buckets = null, masks = null;
  let rereadKnown = false;  // the second reading (lookAlikes) takes dictionary words in mid-sentence too: on for Light, which has no masked-LM check for them
  let SP = new Set(), BF = {}, spCommon = 10, spForeignMin = 2, foreignLast = null, USE = {}, listed = new Map(), minedFixes = new Map();
  // Rule toggles (rules.js): `R` is the writer's override map, passed down from NitpickyGrammar.correct; none = the rules as shipped.
  const on = (R, id) => globalThis.NitpickyRules.on(R, id);

  function load(doc, tier = globalThis.NITPICKY_TIER) {
    words = new Set(doc.words);
    lower = new Set(doc.words.map((w) => w.toLowerCase()));
    counts = new Map(Object.entries(doc.counts));
    for (const w of LISTS.filtered) counts.set(w, Math.max(counts.get(w) || 0, 400));  // spell.py FILTERED_COUNT
    pairs = new Map(Object.entries(doc.pairs));
    misspellings = new Set(doc.misspellings.filter((w) => !LISTS.listed_off.has(w)));
    S = doc.settings;
    informal = new Set(doc.informal);
    F = doc.flags || {};
    chat = new Set([...(doc.chat || []), ...LISTS.slang]);
    const parts = tier === "desk" ? doc.sp : doc.sp_browser;
    SP = new Set(Object.keys(parts || {}).filter((p) => parts[p]));
    spCommon = doc.sp_common ?? 10;
    spForeignMin = doc.sp_foreign_min ?? 2;
    BF = doc.bf || {};
    listed = new Map(Object.entries(doc.listed || {}));
    minedFixes = new Map(Object.entries(doc.mined || {}));
    USE = Object.fromEntries(Object.entries(doc.use || {}).map(([k, list]) => [k, ` ${list} `]));  // searched as text: a Map of 310,000 words would take far more memory
    foreignLast = null;  // the memo of foreignText belongs to the data it was asked of
    channel = lexicon = buckets = masks = null;
    if (F.channel) {
      channel = { edits: new Map(Object.entries(doc.channel.edits)), chars: new Map(Object.entries(doc.channel.chars)), drops: 0 };
      for (const [key, n] of channel.edits) if (key.startsWith("del|") && key.endsWith("|'")) channel.drops += n;
      // spell.py lexicon(): dictionary words seen in web text that the dictionary has in lowercase (a name it has only
      // capitalized, "Emma", is never offered), ASCII, under their key without apostrophes; keys by length
      lexicon = new Map();
      buckets = [];
      for (const w of words) {
        if (w !== w.toLowerCase() || count(w) < S.LEXICON_MIN || !/^[\x00-\x7f]*$/.test(w)) continue;
        const key = w.replaceAll("'", "");
        if (!lexicon.has(key)) { lexicon.set(key, []); (buckets[key.length] ||= []).push(key); }
        lexicon.get(key).push(w);
      }
      for (const name of LISTS.names) counts.set(name, count(name.toLowerCase()));
      masks = buckets.map((keys) => keys && Int32Array.from(keys, letterMask));
    }
  }

  const known = (w) => words.has(w) || lower.has(w.toLowerCase());
  const count = (w) => counts.get(w) || 0;
  const inUse = (list, w) => !!USE[list] && USE[list].includes(` ${w} `);  // spell.py uses(): "slips", "used" and "starts"
  const pairCount = (p) => pairs.get(p) || 0;
  const opensSentence = (before) => !/[\p{L}\p{N}_]/u.test(before) || /[.!?]["')\]]*\s+$/.test(before) && !afterTitle(before);  // spelling_edits' `start`
  // spell.py after_title: a title, an abbreviation or an initial and its full stop, so a Capitalized word next is a name ("Dr. Failey").
  const NO_STOP = new Set("al approx capt cf cmdr col dr e.g etc fig gen gov hon i.e jr lt maj messrs mr mrs ms mx ph.d pres prof rep rev sen sgt sr st vs".split(" "));
  function afterTitle(before) {
    const word = before.match(/(?<![\p{L}\p{N}_.])([\p{L}\p{N}_.]*)\.["')\]]*\s+$/u)?.[1];
    return word !== undefined && (NO_STOP.has(word.toLowerCase()) || /^(?:\p{L}\.)*\p{L}$/u.test(word));
  }
  const isAlpha = (w) => /^\p{L}+$/u.test(w);
  const isLower = (w) => /\p{Ll}/u.test(w) && !/\p{Lu}|\p{Lt}/u.test(w);
  const isUpper = (w) => /\p{Lu}/u.test(w) && !/\p{Ll}/u.test(w);

  function oneEdit(word) {
    const out = new Set();
    for (let i = 0; i <= word.length; i++) {
      const a = word.slice(0, i), b = word.slice(i);
      if (b) out.add(a + b.slice(1));
      if (b.length > 1) out.add(a + b[1] + b[0] + b.slice(2));
      for (const c of LETTERS) {
        if (b) out.add(a + c + b.slice(1));
        out.add(a + c + b);
      }
    }
    out.delete(word);
    return out;
  }

  const LONG_WORD = 20;  // letters (spell.py)
  function twoEdits(word) {
    const out = new Set();
    for (const w1 of oneEdit(word)) for (const w2 of oneEdit(w1)) if (lower.has(w2)) out.add(w2);
    out.delete(word);
    return out;
  }

  function sameCase(source, word) {
    if (isUpper(source) && source.length > 1) return word.toUpperCase();
    return /^\p{Lu}/u.test(source) ? word[0].toUpperCase() + word.slice(1) : word;
  }

  function soundKey(word) {
    let w = word.toLowerCase().replaceAll("'", "");
    for (const [a, b] of [["ph", "f"], ["ck", "k"], ["tion", "shn"], ["ssion", "shn"], ["sion", "shn"], ["cion", "shn"], ["th", "0"], ["wh", "w"],
                          ["qu", "kw"], ["x", "ks"]]) w = w.replaceAll(a, b);
    w = w.replace(/c(?=[eiy])/g, "s").replaceAll("c", "k").replaceAll("q", "k").replaceAll("z", "s");
    w = w.replace(/(.)\1+/g, "$1");
    return w.slice(0, 1) + w.slice(1).replace(/[aeiouy]/g, "");
  }

  function split(word) {
    if (known(word)) return null;
    const digits = word.match(/^([A-Za-z]+)(\d+)$|^(\d+)([A-Za-z]+)$/);
    if (digits) {
      const [a, b] = digits.slice(1).filter(Boolean);
      return known(a) || known(b) ? `${a} ${b}` : null;
    }
    if (!isAlpha(word)) return null;
    const options = [];
    for (let i = 1; i < word.length; i++) {
      const a = word.slice(0, i), b = word.slice(i);
      const half = (s) => known(s) && (s.length > 2 || isListed("short_words", s));
      if (half(a) && half(b)) options.push([a, b]);
    }
    if (!options.length) return null;
    // Python: max by (the rarer half's count, the pair itself) — ties go to the later pair in string order.
    const key = ([a, b]) => Math.min(count(a.toLowerCase()), count(b.toLowerCase()));
    const best = options.reduce((m, o) => (key(o) > key(m) || (key(o) === key(m) && `${o}` > `${m}`) ? o : m));
    return `${best[0]} ${best[1]}`;
  }

  // nitpicky_model/spell.py candidates(): up to k ranked fixes, and whether the first is sure; null if it isn't a misspelling.
  // context (flag 4, with flag 13): options -> {option: score} from the main tagger's label probabilities (contextFor).
  // where: [sentence, start, end] of the word, for keep_rerank (only with context): the answer may then be {ask, finish}, the
  // sentences whose keep probability is wanted and the function that finishes the choice with them (edits() drives it).
  // start: the word opens a sentence (SP "starts": a Capitalized one is checked there when its use says it is a slip).
  function candidates(word, left = "", right = "", k = 3, margin = 2.0, context = null, where = null, R = undefined, start = false) {
    // rule "names": off = a capitalized word ("Cach") is checked anywhere, not only where the dictionary lacks it in lowercase (spell.py's `title`)
    const capital = /^\p{Lu}/u.test(word) && isLower(word.slice(1));
    // SP "listed_caps": a listed misspelling is no name, even Capitalized ("Nowdays" opening a sentence); only the listed words
    const title = capital && (!on(R, "names") || SP.has("listed_caps") && misspellings.has(word.toLowerCase()));
    const opens = capital && !title && start && SP.has("starts") && word.length > 3;
    if (irregular(word, R)) return null;
    const name = capital && nearName(word, left);
    if (name) return { words: [name], sure: true };
    if (!isAlpha(word) || known(word) || word.length < 3 || !(isLower(word) || title || opens) || informal.has(word)) return null;
    if (F.skip && on(R, "chat-words") && (chat.has(word.toLowerCase()) || /(.)\1\1$/.test(word) && !firstLetter(word))) return null;  // "yasss", "sooo": drawn out on purpose
    // "partys", "bodys", "marryed": a y after a consonant
    for (const [end, right] of [["ys", "ies"], ["yed", "ied"]]) {
      const stem = word.slice(0, -end.length);
      if (word.endsWith(end) && stem.length > 1 && !/[aeiou]$/.test(stem) && lower.has((stem + right).toLowerCase()) && lower.has(`${stem}y`.toLowerCase())) return { words: [stem + right], sure: true };
    }
    const w = word.toLowerCase();
    if (mined(w)) return { words: [sameCase(word, mined(w))], sure: true };
    const two = word === w && runTogether(w);
    if (two) return { words: [two], sure: true };
    left = left.toLowerCase();
    right = right.toLowerCase();
    const apostrophe = [];
    for (let i = 1; i < w.length; i++) {
      const c = w.slice(0, i) + "'" + w.slice(i);
      if (lower.has(c) && count(c) >= S.APOSTROPHE_MIN) apostrophe.push(c);
    }
    if (apostrophe.length) return { words: [sameCase(word, apostrophe.reduce((m, c) => (count(c) > count(m) ? c : m)))], sure: true };
    const viaChannel = F.channel && on(R, "channel"), withContext = F.context && on(R, "context");
    const minLen = viaChannel ? S.CHANNEL_COMMON_MIN_LEN : S.COMMON_MIN_LEN;
    if (S.COMMON_RULE && w.length >= minLen && count(w) >= S.COMMON_UNKNOWN && !misspellings.has(w) && !(SP.has("real") && inUse("slips", w))) return null;
    // SP "listed": the list's one correction
    if (SP.has("listed") && !opens && listedFix(w)) return { words: [sameCase(word, listedFix(w))], sure: true };
    if (isListed("other_languages", w) || doer(w)) return null;  // "muy" is no "may"
    const whole = word === w && firstLetter(w);
    if (whole) return { words: [whole], sure: true };
    if (viaChannel) {
      // SP "used": a word of its own ("submachine" is no "submarine") is left, but "wednsday" is in the writers' list too
      const settle = (c) => (SP.has("used") && c && !(!capital && isName(c.words[0])) && !misspellings.has(w) && inUse("used", w) && !spSame(word, c.words[0]) ? null : c);
      const c = channelPick(word, w, withContext ? context : null, withContext && context ? where : null, R, opens);
      return c && c.ask ? { ask: c.ask, finish: (keeps) => settle(c.finish(keeps)) } : settle(c);
    }
    const found = new Map();
    // Two-letter edits grow with the square of the length: skipped above LONG_WORD letters (spell.py), so a keysmash can't stall.
    if ([...w].length <= LONG_WORD) for (const c of twoEdits(w)) if (soundKey(c) === soundKey(w)) found.set(c, 2);
    for (const c of oneEdit(w)) if (lower.has(c) && !(S.FIRST_LETTER_RULE && c === w.slice(1) && w[0] !== w[1])) found.set(c, 1);
    const s = split(w);
    if (s && s.includes(" ") && pairCount(s) >= S.SPLIT_PAIR_MIN) found.set(s, 1);
    if (!found.size) return null;
    const ln = (x) => Math.log(x + 1);
    const score = (c) => {
      const parts = c.split(" "), first = parts[0], last = parts[parts.length - 1];
      let v = ln(count(first)) + 2 * ln(pairCount(`${left} ${first}`)) + 2 * ln(pairCount(`${last} ${right}`));
      if (parts.length === 2) v = Math.min(v, ln(count(last)) + 2 * ln(pairCount(`${first} ${last}`)) + 2 * ln(pairCount(`${last} ${right}`)));
      return v - 2.0 * (found.get(c) - 1) + (soundKey(c.replaceAll(" ", "")) === soundKey(w) ? S.SOUND_BONUS : 0);
    };
    const ranked = [...found.keys()].sort((a, b) => score(b) - score(a));
    if (count(ranked[0].split(" ")[0]) < S.RATIO_MIN * Math.max(count(w), 1)) return null;
    const need = margin + (found.get(ranked[0]) === 2 ? S.TWO_EDIT_EXTRA : 0);
    const sure = (ranked.length === 1 || score(ranked[0]) - score(ranked[1]) >= need)
      && !(found.get(ranked[0]) === 2 && count(ranked[0].split(" ")[0]) < S.TWO_EDIT_MIN_COUNT);
    const shown = ranked.filter((c) => count(c.split(" ")[0]) >= S.CHOICE_MIN_COUNT).slice(0, k);
    const cased = (c) => (c.includes(" ") ? sameCase(word, c.split(" ")[0]) + " " + c.split(" ")[1] : sameCase(word, c));
    return { words: (sure ? ranked.slice(0, 1) : (shown.length ? shown : ranked.slice(0, 1))).map(cased), sure };
  }

  // Optimal string alignment distance (letter swaps count one) if it is at most `max`, else max + 1: a DP over the band
  // |i - j| <= max, stopped once two rows in a row are past `max` (a swap can step over one row). rapidfuzz's OSA.distance.
  const BIG = 1 << 20, ROWS = [new Int32Array(128), new Int32Array(128), new Int32Array(128)];
  function osaWithin(a, b, max) {
    const n = a.length, m = b.length;
    if (Math.abs(n - m) > max) return max + 1;
    if (m + 2 > ROWS[0].length) for (let r = 0; r < 3; r++) ROWS[r] = new Int32Array(m + 2);
    let [prev2, prev, cur] = ROWS;
    for (let j = 0; j <= Math.min(m, max) + 1 && j <= m; j++) prev[j] = j;
    if (max + 1 <= m) prev[max + 1] = BIG;
    let prevMin = 0;
    for (let i = 1; i <= n; i++) {
      const lo = Math.max(1, i - max), hi = Math.min(m, i + max);
      cur[lo - 1] = lo === 1 ? i : BIG;
      let rowMin = lo === 1 ? i : BIG;
      for (let j = lo; j <= hi; j++) {
        let v = Math.min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (a.charCodeAt(i - 1) === b.charCodeAt(j - 1) ? 0 : 1));
        if (i > 1 && j > 1 && a.charCodeAt(i - 1) === b.charCodeAt(j - 2) && a.charCodeAt(i - 2) === b.charCodeAt(j - 1)) v = Math.min(v, prev2[j - 2] + 1);
        cur[j] = v;
        if (v < rowMin) rowMin = v;
      }
      if (hi + 1 <= m) cur[hi + 1] = BIG;
      if (rowMin > max && prevMin >= max) return max + 1;
      prevMin = rowMin;
      const spare = prev2;
      prev2 = prev;
      prev = cur;
      cur = spare;
    }
    return Math.min(prev[m], max + 1);
  }

  // The letters a-z a word has, as bits. A letter one string has and the other lacks costs an edit, and a substitution covers at
  // most one of each side, so OSA distance >= the larger count: an exact filter before the scan's DP.
  function letterMask(w) {
    let m = 0;
    for (let i = 0; i < w.length; i++) { const c = w.charCodeAt(i) - 97; if (c >= 0 && c < 26) m |= 1 << c; }
    return m;
  }
  function bits(x) {
    x -= (x >>> 1) & 0x55555555;
    x = (x & 0x33333333) + ((x >>> 2) & 0x33333333);
    return (((x + (x >>> 4)) & 0x0f0f0f0f) * 0x01010101) >>> 24;
  }

  // spell.py align(): how a typist turned `word` into `typo`, as an optimal string alignment's edits ("^": the word's start).
  function align(typo, word) {
    const n = word.length, m = typo.length, w = "^" + word;
    const d = Array.from({ length: n + 1 }, (_, i) => Array.from({ length: m + 1 }, (_, j) => (i * j ? 0 : i + j)));
    const swap = (i, j) => i > 1 && j > 1 && word[i - 1] === typo[j - 2] && word[i - 2] === typo[j - 1] && word[i - 1] !== word[i - 2];
    for (let i = 1; i <= n; i++) {
      for (let j = 1; j <= m; j++) {
        d[i][j] = Math.min(d[i - 1][j] + 1, d[i][j - 1] + 1, d[i - 1][j - 1] + (word[i - 1] !== typo[j - 1] ? 1 : 0), swap(i, j) ? d[i - 2][j - 2] + 1 : n + m);
      }
    }
    const ops = [];
    let i = n, j = m;
    while (i || j) {
      if (i && j && word[i - 1] === typo[j - 1] && d[i][j] === d[i - 1][j - 1]) { i--; j--; }
      else if (swap(i, j) && d[i][j] === d[i - 2][j - 2] + 1) { ops.push(["trans", word[i - 2], word[i - 1]]); i -= 2; j -= 2; }
      else if (i && j && d[i][j] === d[i - 1][j - 1] + 1) { ops.push(["sub", word[i - 1], typo[j - 1]]); i--; j--; }
      else if (i && d[i][j] === d[i - 1][j] + 1) { ops.push(["del", w[i - 1], word[i - 1]]); i--; }
      else { ops.push(["ins", w[i], typo[j - 1]]); j--; }
    }
    return ops;
  }

  // spell.py channel_logp(): log P(typo | word) under the error model; a word's apostrophe the typo lacks is one drop.
  function channelLogp(typo, word) {
    word = word.toLowerCase();  // a name
    const { edits: E, chars: C } = channel;
    if (word.includes("'") && !typo.includes("'")) {
      const rate = Math.log((channel.drops + 0.5) / ((C.get("'") || 0) + 15));
      return (word.split("'").length - 1) * rate + channelLogp(typo, word.replaceAll("'", ""));
    }
    let sum = 0;
    for (const [op, a, b] of align(typo, word)) {
      sum += Math.log(((E.get(`${op}|${a}|${b}`) || 0) + 0.5) / ((C.get(op === "del" || op === "trans" ? a + b : a) || 0) + 15));
    }
    return sum;
  }

  // spell.py channel_pick's order: the higher rank first, ties in string order (the same candidates always come out the same way).
  const order = (r) => (a, b) => (r.get(a) > r.get(b) ? -1 : r.get(a) < r.get(b) ? 1 : a < b ? -1 : a > b ? 1 : 0);
  // keep_rerank's re-sort: the k best get w times the logit of their keep probability (clamped to +-clamp) added to their rank, and
  // are sorted again; the rest follow in their order. Returns the list and the new ranks.
  function rerankTop(ranked, rank, keeps, k, w, clamp) {
    const again = new Map(rank), top = ranked.slice(0, k);
    top.forEach((c, i) => {
      const p = Math.min(Math.max(keeps[i], 1e-6), 1 - 1e-6);
      again.set(c, again.get(c) + w * Math.max(-clamp, Math.min(clamp, Math.log(p / (1 - p)))));
    });
    return { list: [...top].sort(order(again)).concat(ranked.slice(k)), rank: again };
  }

  // spell.py same_word(): the same first letters (3 or more), then an ending each
  const FORM_ENDINGS = new Set(["", "s", "es", "d", "ed", "ing", "r", "er", "ly", "y", "ies", "ied", "e", "n", "'s", "al", "ion", "or"]), INFLECT_GAP = 12;
  // two forms of one irregular verb: "knew" and "know"
  const oneVerb = (a, b) => globalThis.NitpickyRulesNew.irregulars().verbs.some((v) => v.includes(a) && v.includes(b));
  function sameWord(a, b) {
    let n = 0;
    while (n < a.length && a[n] === b[n]) n++;
    return a !== b && n >= 3 && FORM_ENDINGS.has(a.slice(n)) && FORM_ENDINGS.has(b.slice(n));
  }
  // spell.py keep_ending() (SP "inflect"): of two forms of one word, the one with the typo's last two letters goes first ("senarios": "scenarios", not "scenario")
  function keepEnding(w, list, rank, k = BF.k) {
    const first = list[0], end = w.slice(-2), away = (c) => osaWithin(w.replaceAll("'", ""), c.replaceAll("'", ""), 3);
    if (first.includes(" ") || first.slice(-2) === end) return list;
    const other = list.slice(1, k).find((c) => !c.includes(" ") && c.slice(-2) === end && sameWord(c, first) && away(c) <= away(first)
      && rank.get(first) - rank.get(c) <= INFLECT_GAP);
    return other ? [other, ...list.filter((c) => c !== other)] : list;
  }

  // The second reading (lookAlikes): a word is compared with words this common, this many times commoner than itself, at most k; one replaces it when the
  // tagger is unsure of the word (keep logit below low) and surer of the other by gap. pair: from this count a word is seen beside the next one.
  const REREAD = { common: 200, ratio: 5, k: 6, low: 3.5, gap: 4, sure: 5.9, pair: 3 };
  // How much better the letters alone (typed) must explain one word than another: for swapped letters to need no reading, for a candidate to be left out of
  // the reading, and for the layer's word to beat the model's.
  const SLIP_LEAD = 4, LETTERS_GAP = 5, OWN_LEAD = 3;
  // channelPick: a rare word counts when the slip is this rare and long, and its letters lead every other word's by this much
  const CLEAR_COUNT = 2, CLEAR_LEN = 6, CLEAR_TYPED = -8, RARE_LEAD = 2.5, RIVAL_TYPED = -9;
  const FAR = -7, MADE_COUNT = 20;  // letters this far apart are a weak reason for a fix; a word is a part of another from this count
  // A capitalised word that opens a sentence is a slip and no name from this length, for a word this common, this near and this far ahead of the rest
  const NAME = { min: 5, far: 7, len: 8, count: 20, typed: -5, lead: 4, plain: 7 };
  // The picker's weights beside the channel's, fitted on real slips and their corrections. plain: the reading the first plain word needs when a bolder one leads
  const RANK = { count: .53, context: .67, keep: 1.1, doubled: 2.8, consonants: 1.8, letters: 1.5, end: 1.3, sure: -1.39, first: -3, possessive: -8, plain: .8 };
  const sorted = (s) => [...s].sort().join("");
  // Two neighbouring letters of `w` typed the other way round give `x`, apostrophes aside ("donw": "down", "cnat": "can't").
  function slipped(w, x) {
    x = x.replaceAll("'", "");
    return w !== x && w.length === x.length && swapped(w, x) && osaWithin(w, x, 1) === 1;
  }
  // The same first five letters: which form of the word it is, only the sentence tells ("romantical": "romantic", "romantically").
  const oneStem = (a, b) => a.length >= 5 && b.length >= 5 && a.slice(0, 5) === b.slice(0, 5);
  // How well `word` explains the letters `typo`, whatever the sentence says.
  const typed = (typo, word) => channelLogp(typo, word) + S.FREQ_WEIGHT * Math.log(count(word.split(" ")[0]) + 1);
  const bestBy = (list, f) => list.length ? list.reduce((m, x) => (f(x) > f(m) || (f(x) === f(m) && x < m) ? x : m)) : undefined;
  // What the letters say beyond the channel's edits: a letter doubled or left single, a vowel swapped, letters in another order and a kept ending are the
  // usual slips; a new first letter and a possessive are not.
  function letters(w, x) {
    if (x.includes(" ") || (x.includes("'") && !x.endsWith("'s"))) return 0;  // "my hed hurts": no "he'd"
    const y = x.replaceAll("'", "").toLowerCase(), single = (s) => s.replace(/(.)\1+/g, "$1"), consonants = (s) => s.replace(/[aeiouy]/g, "");
    const a = single(w), b = single(y), swap = slipped(w, y);
    return (a === b ? RANK.doubled : 0) + (swap || consonants(a) === consonants(b) ? RANK.consonants : 0) + (sorted(w) === sorted(y) ? RANK.letters : 0)
      + (swap || w.slice(-2) === y.slice(-2) ? RANK.end : 0) + (w[0] !== y[0] ? RANK.first : 0) + (x.endsWith("'s") ? RANK.possessive : 0);
  }

  // spell.py plain_slip(): a long word that is a common one but for a letter doubled or left single ("Personaly"), or, longer still, for a vowel or two
  // letters the other way round ("Definetely"): no name is that near.
  function plainSlip(w, x) {
    const single = (s) => s.replace(/(.)\1+/g, "$1"), unseen = count(w) <= Math.max(CLEAR_COUNT, count(x) / 200);  // "Watters" and "Wallington" are people
    return (w.length >= NAME.plain && count(x) >= NAME.count && single(w) === single(x) && (unseen || w.length < x.length))
      || (w.length >= NAME.plain + 2 && unseen && count(x) >= 5 * NAME.count && w.slice(-3) === x.slice(-3) && letters(w, x) >= RANK.consonants);
  }

  // spell.py rare_use(): slips of the dictionary words in reach more than explain how often w is seen.
  function rareUse(w, found) {
    const near = [...found].filter((c) => !c.includes(" "));
    if (!inUse("used", w) && near.some((c) => plainSlip(w, c))) return true;
    return near.length > 0 && !inUse("used", w) && !inUse("starts", w)
      && (Math.log(4) - Math.max(...near.map((c) => Math.log(100 * Math.max(count(c), 1)) + channelLogp(w, c))) < S.START_USE || noName(w, found));
  }
  // spell.py first_letter(): a first letter missing or typed before the word ("articularly", "sbegan"), or a third s at its end ("addresss").
  function firstLetter(w) {
    if (count(w) > 2 || w.length < 5 || !/^[a-z]+$/.test(w) || inUse("used", w) || inUse("terms", w)) return null;
    if (w.endsWith("sss")) return w.length > 5 && known(w.slice(0, -1)) && count(w.slice(0, -1)) >= 20 ? w.slice(0, -1) : null;
    const near = [...oneEdit(w)].filter((c) => !c.includes("'") && count(c) >= 50 && known(c)), x = new Set(near).size === 1 ? near[0] : "";
    if (x && x.slice(1) === w) return count(x) >= (w.length > 5 ? 200 : 1000) ? x : null;
    return x && x === w.slice(1) && w.length > 5 && !"aei".includes(w[0]) && count(x) >= 200 && !isListed("after_letter", x) ? x : null;
  }
  // Somebody who does it, made of a word ("commenters", "promenaders"), and no slip of "-or" or of a doubled letter ("visiter", "controler").
  function doer(w) {
    const base = (/^([a-z]{4,}[a-xz])ers?$/.exec(w) || [])[1];
    return !!base && [base, `${base}e`].some((b) => count(b) >= MADE_COUNT && known(b)) && !known(`${base}or`) && !known(`${base}${base.at(-1)}er`);
  }
  // `w` is a known word with an ending or a beginning, or two of them ("payings", "untasty", "modlist"), and `x` has nothing of it.
  function madeOf(w, x) {
    const part = (s, n) => s.length >= n && count(s) >= MADE_COUNT && known(s);
    return ["s", "es", "ed", "al", "er"].some((e) => w.endsWith(e) && part(w.slice(0, -e.length), 5) && !x.startsWith(w.slice(0, -e.length - 1)))
      || ["un", "non", "re", "over", "under"].some((p) => w.startsWith(p) && part(w.slice(p.length), 4) && !x.endsWith(w.slice(p.length + 1)))
      || [...w].some((_, i) => i >= 3 && i < w.length - 3 && part(w.slice(0, i), 3) && part(w.slice(i), 4));
  }
  // A long word no writer uses, letters away from one word and far from every other: a slip even with a capital ("Luckilly I could").
  function noName(w, found) {
    if (count(w) > 0 || w.length < NAME.len) return false;
    const t = new Map([...found].map((x) => [x, typed(w, x)])), top = bestBy([...found].filter((x) => !/[ ']/.test(x)), (x) => t.get(x));
    return top !== undefined && count(top) >= NAME.count && !risky(w, top) && t.get(top) >= NAME.typed
      && [...found].every((x) => x === top || oneStem(x, top) || t.get(top) - t.get(x) >= NAME.lead);
  }
  const isName = (word) => LISTS.names.has(word);
  // "HEllo", "THe": shift held too long on an everyday word. The word as it was meant, or null ("PCs" and "PhDs" are right).
  function twoCapitals(word, opens) {
    const w = word.toLowerCase();
    if (!/^[A-Z]{2}[a-z]+$/.test(word) || /^..s$/.test(word) || !words.has(w) || count(w) < 200) return null;
    return opens ? word[0] + w.slice(1) : w;
  }
  // The everyday name a capitalized word nobody else writes is a slip of ("Wednsday", "Phillipines").
  function nearName(word, left) {
    const w = word.toLowerCase(), place = isListed("names_follow", left);  // "in Itlay": no person
    if (!channel || w.length < (place ? NAME.min - 1 : NAME.min) || !/^[\x00-\x7f]*$/.test(w) || known(w) || count(w) > CLEAR_COUNT) return null;
    // "Californias" and "Bostoned" are made of the name, "Lindon" and "Caminada" are other people's
    const slip = (key) => {
      if (key[0] !== w[0] || w.startsWith(key)) return false;
      const away = osaWithin(w, key, 2);
      return away === 1 ? (w.length > key.length ? letters(w, key) >= RANK.consonants : place || (w.length >= NAME.far && w.slice(0, -1) !== key.slice(0, -1)) || w.length !== key.length || slipped(w, key))
        : away === 2 && w.length > NAME.far && letters(w, key) >= RANK.consonants;
    };
    const near = [...NAME_OF].filter(([key, name]) => !name.includes("'") && slip(key)).map(([, name]) => name);
    return near.sort((a, b) => typed(w, b) - typed(w, a))[0] || null;
  }
  // The next word of `text` is one of the names or a slip of one ("to thrusday").
  function nameNext(text) {
    const w = (text.match(WORD)?.[0] || "").toLowerCase();
    return !!channel && w.length >= NAME.min && /^[\x00-\x7f]*$/.test(w)
      && [...NAME_OF.keys()].some((n) => n === w || (n[0] === w[0] && !known(w) && osaWithin(w, n, 2) <= 2 && letters(w, n) >= RANK.consonants));
  }
  // The one word people mean by a listed misspelling ("ommited": "omitted", not "committed"), without the entries that mean something else.
  const listedFix = (w) => (LISTS.listed_off.has(w) ? undefined : listed.get(w));

  // spell.py channel_pick() (flag 13): every lexicon word within 2 edits (3 from LONG_EDITS_AT letters) or a common two-word split,
  // ranked by log P(typo | word) + FREQ_WEIGHT log count + CONTEXT_WEIGHT context. CHANNEL_MARGIN is 0, so the first is always sure.
  // opens: a Capitalized word that opens a sentence, checked only when slips more than explain its use.
  function channelPick(word, w, context, where, R, opens = false) {
    const cut = w.length < S.LONG_EDITS_AT ? 2 : 3, found = new Set();
    const mine = letterMask(w);
    for (let n = Math.max(1, w.length - cut); n <= w.length + cut; n++) {
      const keys = buckets[n] || [], m = masks[n];
      for (let i = 0; i < keys.length; i++) {
        if (bits(m[i] & ~mine) > cut || bits(mine & ~m[i]) > cut || osaWithin(w, keys[i], cut) > cut) continue;
        for (const c of lexicon.get(keys[i])) found.add(c);
      }
    }
    found.delete(w);
    if (!opens) for (const [key, name] of NAME_OF) if (osaWithin(w, key, cut) <= cut) { found.delete(name.toLowerCase()); found.add(name); }
    if (S.FIRST_LETTER_RULE && w[0] !== w.slice(1, 2)) found.delete(w.slice(1));
    if (F.affix && on(R, "affix")) for (const c of [...found]) if (!keepsAffix(w, c)) found.delete(c);  // Affixes, risky fixes and other languages
    // "watchs" is "watches", not "watch's"
    if (w.endsWith("s")) {
      const plural = (c) => c.endsWith("'s") && [`${c.slice(0, -2)}s`, `${c.slice(0, -2)}es`, `${c.endsWith("y's") ? c.slice(0, -3) : "-"}ies`].some((p) => found.has(p) && count(p) > count(c));
      for (const c of [...found].filter(plural)) found.delete(c);
    }
    const s = split(w);
    if (s && s.includes(" ") && pairCount(s) >= S.SPLIT_PAIR_MIN) found.add(s);
    // "doubtedly" isn't "undoubtedly", and a far word is no fix for one made of a word ("payings", "untasty", "modlist") or for a short one
    const T = new Map([...found].map((c) => [c, typed(w, c)]));
    for (const c of [...found]) if (["un", "in", "dis", "non", "mis"].some((p) => c === p + w) || (T.get(c) < FAR && (w.length <= CLEAR_LEN || (!c.includes(" ") && madeOf(w, c))))) found.delete(c);
    if (!found.size || (opens && !rareUse(w, found))) return null;
    const cased = (c) => (c.includes(" ") ? sameCase(word, c.split(" ")[0]) + " " + c.split(" ")[1] : sameCase(word, c));
    const model = context ? context([...found].map(cased)) : {};
    const rank = new Map([...found].map((c) => [c, channelLogp(w, c) + letters(w, c) + RANK.count * Math.log(Math.min(...c.split(" ").map(count)) + 1)
      + RANK.context * (model[cased(c)] ?? 0)]));
    let ranked = [...found].sort(order(rank));
    // A word is common enough to be meant if it is seen RATIO_MIN times as often as the slip ("barkd" is "barked", however rare that is), or if the slip is
    // no word anybody writes and nothing else is near its letters ("hurreidly": "hurriedly")
    const common = (x) => count(x.split(" ")[0]) >= S.RATIO_MIN * Math.max(count(w), 1) || (w.endsWith("d") && x === `${w.slice(0, -1)}ed`);
    const clear = (x) => count(w) <= CLEAR_COUNT && w.length >= CLEAR_LEN && !x.includes(" ") && !x.endsWith(w) && T.get(x) >= CLEAR_TYPED && !risky(w, x)
      && [...found].every((y) => y === x || T.get(x) - T.get(y) >= (oneStem(x, y) ? 0 : RARE_LEAD));
    const nearest = (rare) => bestBy(ranked.filter((x) => common(x) !== rare), (x) => T.get(x));
    const rare = nearest(true);
    if (rare !== undefined) {
      const usual = nearest(false);
      if (clear(rare)) ranked = [rare, ...ranked.filter((c) => c !== rare)];
      else if (w.length >= CLEAR_LEN && count(w) <= CLEAR_COUNT && usual !== undefined && T.get(usual) >= RIVAL_TYPED && T.get(rare) - T.get(usual) < RARE_LEAD) ranked = ranked.filter(common);  // "ghotic" is "gothic", whatever "photic" is
    }
    // spell.py channel_pick's decide(): the first of `list` if it is commoner than the word by RATIO_MIN
    const decide = (list, r) => {
      if (!common(list[0]) && !clear(list[0])) return null;
      // "risky": a new first letter or 3+ changes must beat a runner-up by RISKY_GAP; otherwise the writer gets a list
      if (F.risky && on(R, "risky") && risky(w, list[0]) && !(list.length > 1 && r.get(list[0]) - r.get(list[1]) >= S.RISKY_GAP)) {
        const shown = list.filter((c) => count(c.split(" ")[0]) >= S.CHOICE_MIN_COUNT).slice(0, 3);
        return { words: (shown.length ? shown : list.slice(0, 1)).map(cased), sure: false };
      }
      return { words: [cased(list[0])], sure: true };
    };
    let before = decide(ranked, rank);
    if (!BF.keep_rerank || !where) return before;
    // "tripple": "cripple" is too bold a fix to be sure of, but it doesn't stand in the way of "triple"
    let mustRead = false;
    if (before && !before.sure && w.length >= CLEAR_LEN && where[3] && !listed.has(w)) {
      const plain = ranked.filter((c) => !risky(w, c) && common(c) && !c.endsWith(w));
      if (plain.some((c) => T.get(c) >= CLEAR_TYPED && ranked.every((x) => T.get(x) - T.get(c) < LETTERS_GAP))) {
        [ranked, mustRead] = [plain, true];
        before = decide(ranked, rank);
      }
    }
    if (BF.rerank_order && !(before && before.sure)) return before;  // the reading picks WHICH word, never WHETHER
    // "keep_rerank": the k best are put in the sentence and the main tagger reads each in place; its keep probability (as a
    // logit clamped to +-clamp) is added at weight w ("motives denigy the": density 0.54, deny 0.999).
    // Before it, two letters typed the other way round, and nothing else near: no reading beats that ("a wrong trun": turn)
    const slip = ranked.find((c) => slipped(w, c));
    if (slip !== undefined && ranked.every((c) => c === slip || sameWord(c, slip) || T.get(slip) - T.get(c) >= SLIP_LEAD)) return decide([slip, ...ranked.filter((c) => c !== slip)], rank);
    // It picks among words that explain the letters about as well: "brokn" is no "brown", however well that reads
    const nearestOf = bestBy(ranked, (c) => T.get(c));
    ranked = ranked.filter((c) => T.get(nearestOf) - T.get(c) < LETTERS_GAP || oneStem(c, nearestOf));
    const top = ranked.slice(0, BF.k), [sentence, start, end] = where;
    return { ask: top.map((c) => sentence.slice(0, start) + cased(c) + sentence.slice(end)), finish: (keeps) => {
      const again = rerankTop(ranked, rank, keeps, BF.k, RANK.keep, BF.clamp);
      const list = SP.has("inflect") ? keepEnding(w, again.list, again.rank) : again.list, x = list[0], at = top.indexOf(x);
      if (mustRead && !(at >= 0 && keeps[at] >= RANK.plain)) return null;
      const after = decide(list, again.rank);
      // how often such a pick is what the writer meant, fitted on real slips: under RANK.sure the word is left alone
      const logit = (p) => { const q = Math.min(Math.max(p, 1e-6), 1 - 1e-6); return Math.max(-BF.clamp, Math.min(BF.clamp, Math.log(q / (1 - q)))); };
      const score = .99 + .16 * T.get(x) - .46 * Math.log(count(w) + 1) + .44 * (at >= 0 ? logit(keeps[at]) : 0) + .27 * (model[cased(x)] ?? 0) - (x[0].toLowerCase() !== w[0] ? .57 : 0);
      const settled = after && (!after.sure || listed.has(w) || score >= RANK.sure || x.includes(" ") || (w.length >= CLEAR_LEN && letters(w, x) >= RANK.consonants)) ? after : null;
      return settled && before && before.sure && (!settled.sure || settled.words[0] === before.words[0]) ? before : settled;  // a sure word is no less sure for its rivals being gone ("cetchup")
    } };
  }

  // everyday_mlm.candidates' search (mlm.js): the lexicon words whose key (without apostrophes) is within `cut` OSA edits of `key`.
  function lexiconNear(key, cut) {
    const mine = letterMask(key), found = [];
    for (let n = Math.max(1, key.length - cut); n <= key.length + cut; n++) {
      const keys = buckets[n] || [], m = masks[n];
      for (let i = 0; i < keys.length; i++) {
        if (bits(m[i] & ~mine) > cut || bits(mine & ~m[i]) > cut || osaWithin(key, keys[i], cut) > cut) continue;
        found.push(...lexicon.get(keys[i]));
      }
    }
    return found;
  }

  // spell.py look_alikes(): the far commoner words one letter away from `word` that the tagger should compare it with in place ("how are you
  // dong": "doing"). Only words the layer above leaves alone: dictionary words, short ones and the ones it takes for the writer's.
  const swapped = (a, b) => sorted(a) === sorted(b);  // the same letters in another order ("ma", "am")
  function lookAlikes(word, right, opens, R) {
    const w = word.toLowerCase(), capital = word !== w;
    const left = capital || known(word) || w.length < 4 || spLeave(word, R) || count(w) >= S.COMMON_UNKNOWN;
    if (!/^[a-z]{2,9}$/.test(w) || (capital && !(opens && isLower(word.slice(1)))) || !left || (!capital && !rereadKnown && known(word))
      || (w.endsWith("in") && known(`${w}g`))  // "doin", "goin": the writer's
      || informal.has(w) || chat.has(w) || term(w)) return [];
    const own = Math.max(count(w), 1), sure = known(w);
    if (w === "its" || (!sure && [...w].some((_, i) => i && lower.has(`${w.slice(0, i)}'${w.slice(i)}`)))) return [];  // "im", "dont", "its": the apostrophe rules' words
    // "add me", "tow truck": a word seen with the next one more than the other word is, for how common each is, is the one meant
    const beside = pairCount(`${w} ${right}`), goes = (x) => sure && beside >= REREAD.pair && beside / own >= pairCount(`${x} ${right}`) / count(x);
    return lexiconNear(w, 1).filter((x) => x !== w && x.length > 1 && /^[a-z]+$/.test(x) && count(x) >= Math.max(REREAD.common, REREAD.ratio * own)
      && !(sure && (sameWord(w, x) || oneVerb(w, x) || (x[0] !== w[0] && !swapped(w, x)))) && !goes(x))
      .sort((a, b) => count(b) - count(a) || (a < b ? -1 : 1)).slice(0, REREAD.k).map((x) => sameCase(word, x));
  }
  // spell.py reread_pick(): the look-alike that fits where `word` doesn't; p: the tagger's keep probability of the word itself, then of each option.
  function rereadPick(word, options, p) {
    const logit = (x) => { const y = Math.min(Math.max(x, 1e-6), 1 - 1e-6); return Math.log(y / (1 - y)); };
    const rank = options.map((x, i) => logit(p[i + 1]) + 0.5 * Math.log(count(x.toLowerCase())) + channelLogp(word.toLowerCase(), x.toLowerCase()));
    const own = logit(p[0]), best = rank.indexOf(Math.max(...rank));
    return own < REREAD.low && logit(p[best + 1]) >= REREAD.sure && logit(p[best + 1]) - own >= REREAD.gap ? options[best] : null;
  }

  // spell.py's affix and foreign-text helpers.
  // risky(): the fix changes the word's first letter or 3+ letters (apostrophes and spaces aside).
  function risky(w, c) {
    const a = w.replaceAll("'", ""), b = c.replaceAll("'", "").replaceAll(" ", "").toLowerCase();
    return (a[0] !== b[0] && !(a.length >= 5 && slipped(a, b))) || osaWithin(a, b, 2) > 2;  // "ehlpful" is "helpful": two letters swapped are no new first letter
  }
  // keepsAffix(): false when old is one unknown word made of a productive affix on a lexicon word (4+ letters) and new drops it.
  const PREFIXES = ["un", "re", "dis", "pre", "non", "mis", "over", "under", "out", "co", "anti", "de", "sub", "super", "inter"];
  const SUFFIXES = ["ly", "ish", "ness"];
  function keepsAffix(old, neu) {
    const w = old.toLowerCase(), c = neu.toLowerCase();
    if (!isAlpha(w) || !isAlpha(c) || known(w)) return true;
    const stem = (s) => s.length >= 4 && lexicon.has(s);
    return !(PREFIXES.some((p) => w.startsWith(p) && stem(w.slice(p.length)) && !c.startsWith(p))
             || SUFFIXES.some((x) => w.endsWith(x) && stem(w.slice(0, -x.length)) && !c.endsWith(x)));
  }
  // foreign(): 3+ of the sentence's lowercase words (links, handles, tags left out) missing from the dictionary, a quarter of its
  // words or more; chat words and contractions without their apostrophe don't count, words with letters outside ASCII do.
  function foreign(text, minimum = S.FOREIGN_MIN, share = S.FOREIGN_SHARE) {
    const found = text.replace(/\S*[@#/:]\S*/g, " ").match(/[\p{L}\p{M}]+(?:'[\p{L}\p{M}]+)?/gu) || [];
    const contraction = (w) => [...Array(w.length).keys()].slice(1).some((i) => known(w.slice(0, i) + "'" + w.slice(i)));
    // a well-known typo is English: two of them ("i dont konw waht to do") don't make a message foreign
    const typo = (w) => misspellings.has(w) || listed.has(w) || inUse("slips", w);
    const odd = (w) => !/^[\x00-\x7f]*$/.test(w) || (isLower(w) && !known(w) && !chat.has(w) && !contraction(w) && !typo(w));
    const enough = (list) => list.length >= minimum && list.length >= share * found.length;
    const others = found.filter((w) => isListed("other_languages", w)).length;
    if (others >= 2 && others >= share * found.length) return true;
    const unknown = found.filter(odd), english = found.filter((w) => isListed("english", w)).length;
    if (!enough(unknown) || !english) return enough(unknown);
    if (!others && english > unknown.length) return false;  // "can we rescedule to thrusday?"
    // mostly English: a word one letter from a common one is a typo too ("we shoud order pizza tonigt")
    return enough(unknown.filter((w) => w.length < 4 || !/^[\x00-\x7f]*$/.test(w) || !lexiconNear(w, 1).some((x) => count(x) >= REREAD.common)));
  }

  // "foreign_text": the whole message asked with sp_foreign_min, remembered for the last message (one message, many sentences) until the
  // spelling data is loaded again.
  function foreignText(message) {
    if (!foreignLast || foreignLast[0] !== message) foreignLast = [message, foreign(message, spForeignMin)];
    return foreignLast[1];
  }

  // spell.py sp_leave(): a word missing from the dictionary that is the writer's term, name or abbreviation, so no edit may change
  // it: "common" (3+ letters seen sp_common+ times in web text, not a listed misspelling: "gow", "vid"), "vowelless" (a lowercase word
  // without a, e, i, o, u: "rlly", "pfp"). "derived" and "repeat" were measured, not adopted.
  // "terms": a technical word or name that human editors never correct ("ldap"), left by every part
  const term = (word) => SP.has("terms") && inUse("terms", word.toLowerCase());
  // spell.py irregular() (SP "irregular"): "teached" is left to the grammar model and the table of rule "overreg", which runs last
  const irregular = (word, R) => SP.has("irregular") && on(R, "overreg") && globalThis.NitpickyRulesNew.irregularTable().has(word.toLowerCase()) && !known(word);
  // spell.py with_small_word(): a small word and a common one run together ("lecturerof", "hisdistrict"), where the two are seen side by side and no
  // word is a letter away: the words, or null
  const SMALL_FIRST = "the his her their our your this that these those with from was were has have been and for are into very would could should will can not".split(" ");
  const SMALL_LAST = "of and the for with from that was were has have are will is to in on at".split(" ");
  function withSmallWord(w) {
    if (w.length < 7 || count(w) > 1) return null;
    const both = [...SMALL_FIRST.filter((p) => w.startsWith(p)).map((p) => [w.slice(p.length), `${p} ${w.slice(p.length)}`]),
      ...SMALL_LAST.filter((p) => w.endsWith(p)).map((p) => [w.slice(0, -p.length), `${w.slice(0, -p.length)} ${p}`])];
    const two = both.find(([rest, s]) => rest.length > 3 && count(rest) >= 100 && known(rest) && pairCount(s) >= 3);
    return !two || lexiconNear(w, 1).some((x) => x !== w) ? null : two[1];
  }
  // spell.py run_together(): two common words nobody writes as one ("diningroom", "theirown"), where they often stand side by side and no usual word
  // is a letter away ("importand" is "important"); or null
  function runTogether(w) {
    const small = withSmallWord(w);
    if (small) return small;
    if (w.length < 7 || count(w) > 3) return null;
    const s = split(w);
    if (!s || !s.includes(" ") || s.split(" ").some((x) => x.length < 3) || pairCount(s) < S.SPLIT_PAIR_MIN) return null;
    return lexiconNear(w, 1).some((x) => x !== w && count(x) >= 20) ? null : s;
  }
  // spell.py mined() (SP "mined"): the correction editors agree on for this typo, or undefined
  const mined = (word) => (SP.has("mined") ? minedFixes.get(word.toLowerCase()) : undefined);
  // spell.py own_ending(): the layer's fix is one letter from the typed word and keeps its last two letters, the model's word is further away and doesn't;
  // SP "closer": the endings don't matter
  function ownEnding(word, model, fix) {
    let [w, m, f] = [word, model, fix].map((x) => x.toLowerCase());
    if (f.includes(" ") && f.replaceAll(" ", "") === w && m.replace(/[^a-z]/g, "") !== w) return true;  // "fastfood" is "fast food", not "fast"
    if (/ing[.,!?]*$/.test(m) && !f.endsWith("ing") && !w.slice(-3).includes("in") && oneStem(m, f)) return false;  // "without apprecciate": the sentence wants "appreciating"
    if (m !== f && (f === mined(w) || (f === listedFix(w) && !sameWord(m, f) && !oneStem(m, f)))) return true;
    m = m.replace(/[.,!?]+$/, "");
    // the letters say "down" for "donw", whatever the model's "on" makes of the sentence
    if ([w, m, f].every((x) => /^[a-z']+$/.test(x)) && m !== f && !known(w) && !sameWord(m, f) && !oneStem(m, f) && typed(w, f) - typed(w, m) >= OWN_LEAD) return true;
    // "therrefore" is "therefore", not "there"
    return [w, m, f].every((x) => /^[a-z]+$/.test(x)) && ((f.startsWith(m) && f.length - m.length > 2) || SP.has("closer") || SP.has("ending") && f.slice(-2) === w.slice(-2) && m.slice(-2) !== w.slice(-2))
      && osaWithin(w, f, 1) === 1 && osaWithin(w, m, 1) > 1;
  }
  function spLeave(word, R) {
    const w = word.toLowerCase();
    if (!SP.size || !/^[a-z]+$/.test(w) || known(w) || mined(w)) return false;
    if (term(w)) return true;
    if (SP.has("common") && on(R, "web-words") && w.length >= 3 && count(w) >= spCommon && !misspellings.has(w)
      && !(SP.has("real") && w.length > 3 && inUse("slips", w))) return true;  // rule "web-words" (the desktop's set only)
    return SP.has("vowelless") && on(R, "abbreviations") && word === w && !/[aeiou]/.test(w);
  }
  // spell.py sp_same(): the word's letters survive in the replacement (an apostrophe, a space or a capital: "thats" -> "That's"),
  // so only respellings are blocked. A negative's agreement fix ("dont" -> "doesn't") and a dropped plural s ("informations" -> "information")
  // are fixes too (the meaning guard plan).
  // `w` is `x` with one vowel typed as the key beside it ("wprk": "work"): no abbreviation, if nobody writes `w`.
  const KEYS_BY = { a: "qwsz", e: "wrsd", i: "jk", o: "klp", u: "hjy" };
  const vowelSlip = (w, x) => {
    if (w.length !== x.length || w.length < 4) return false;
    const off = [...w].map((c, i) => [c, x[i]]).filter(([a, b]) => a !== b);
    return off.length === 1 && (KEYS_BY[off[0][1]] || "").includes(off[0][0]) && !count(w) && !term(w);
  };
  const spSame = (word, replacement) => {
    const w = word.toLowerCase().replaceAll("'", ""), next = replacement.toLowerCase().replaceAll("’", "'");
    return next.replace(/[^a-z]/g, "").includes(w) || vowelSlip(w, next) || (w.endsWith("nt") && /n't\b/.test(next))
      || (w.endsWith("s") && NO_PLURAL.has(w.slice(0, -1)) && (next.match(/[a-z]+/g) || []).includes(w.slice(0, -1)));
  };
  // spell.py NO_PLURAL: nouns that take no -s, so "informations" -> "information" is a fix (not "thats" -> "that")
  const NO_PLURAL = new Set("information feedback advice equipment furniture homework luggage baggage knowledge software research evidence children women men people".split(" "));

  // spell.py context_scores() (flag 4): per option, log of the main tagger's probability at the misspelled word of replacing it
  // with the option's first token (as the tagger splits it: "don't" -> "do"). `words`: the tagger's [text, start, end]; `top`: per
  // word its 64 likeliest labels as a Map {label id: probability} (tagger-engine.js labelsFor), missing past the model's cut.
  function contextFor(words, top, label2id) {
    return (start, options) => {
      const k = words.findIndex(([, a, b]) => a <= start && start < b), at = k >= 0 && top ? top[k] : null;
      const out = {};
      for (const option of options) {
        if (!at) { out[option] = 0; continue; }
        let token = option.split(" ")[0];
        token = token.endsWith("n't") ? token.slice(0, -3) : token.split("'")[0];
        const id = label2id["$REPLACE_" + token] ?? label2id["$REPLACE_" + token.toLowerCase()];
        out[option] = Math.log((id === undefined ? 0 : at.get(id) || 0) + S.CONTEXT_FLOOR);
      }
      return out;
    };
  }

  const WORD = /[\p{L}\p{M}]+(?:'[\p{L}\p{M}]+)?/gu;
  const isDigit = (ch) => /^\p{Nd}$/u.test(ch);
  const isAlnum = (ch) => /^[\p{L}\p{N}]$/u.test(ch);

  // nitpicky_eval/easy_merge.py document(): a text's word counts and the words it ever capitalizes.
  function documentOf(text) {
    const counts = new Map(), capitalized = new Set();
    for (const m of text.matchAll(WORD)) {
      const w = m[0].toLowerCase();
      counts.set(w, (counts.get(w) || 0) + 1);
      if (m[0] !== w) capitalized.add(w);
    }
    return { counts, capitalized };
  }

  // nitpicky_eval/easy_merge.py spelling_edits(): sure fixes on words no other edit touches. doc: documentOf(the whole text), so a
  // word repeated anywhere counts as repeated (a name or term); guard: a repeated word is still fixed when the fix is sure and the
  // word is never capitalized in the document (learners repeat their typos; names are capitalized).
  // context: (start, options) -> scores (contextFor). keep (keep_rerank, only with context): (sentences, start) -> the main
  // tagger's $KEEP probability at start in each sentence; without it no rerank happens.
  // last: the models' edits are in `taken`, so the second reading (lookAlikes) may add its own.
  // taken: the spans [start, end, replacement] of the edits made so far.
  // A word of a lowercase hyphenated compound whose other parts are dictionary words is prose ("anti-sattelite"), unless it sits in a path or an address.
  function inCompound(src, start, end) {
    const a = start - src.slice(0, start).match(/[A-Za-z/-]*$/)[0].length, b = end + src.slice(end).match(/^[A-Za-z/-]*/)[0].length;
    const all = src.slice(a, b), parts = all.split(/[/-]/);
    return parts.length > 1 && all.split("/").length - 1 <= (end - start > 5 ? 1 : 0) && parts.every(Boolean) && all === all.toLowerCase() && parts.every((p) => p === src.slice(start, end) || known(p))
      && !/[\p{L}\p{N}_@#/\\.:]$/u.test(src.slice(0, a)) && !/^(?:[\p{L}\p{N}_@/]|\.[\p{L}\p{N}_])/u.test(src.slice(b));
  }
  function* walk(src, taken, doc, guard, context, rerank, R, last) {
    // "my freind's": the word is "freind"
    const found = [...src.matchAll(WORD)].map((m) => {
      const own = m[0].endsWith("'s") && /^[\x00-\x7f]*$/.test(m[0]) && !known(m[0]);
      return own ? Object.assign([m[0].slice(0, -2)], { index: m.index }) : m;
    });
    const { counts: seen, capitalized } = doc || documentOf(src);
    const code = F.skip && on(R, "inline-code") ? [...src.matchAll(/`[^`]*`/g)].map((c) => [c.index, c.index + c[0].length]) : [];  // flag 8: the writer's code
    const out = [], prose = [];  // prose: the words no rule below leaves to the writer
    for (const [k, m] of found.entries()) {
      const start = m.index, end = start + m[0].length;
      if (code.some(([a, b]) => a <= start && start < b)) continue;
      if (F.quoted && on(R, "quoted") && start > 0 && QUOTES.includes(src[start - 1]) && QUOTES.includes(src[end])) continue;  // a mention, as in: nor "cach"
      const before = src.slice(Math.max(0, start - 1), start), after = src.slice(end, end + 2);
      if (on(R, "identifiers") && !inCompound(src, start, end) && ((before && ("@#/\\.:_-".includes(before) || isDigit(before))) || (after[0] && isDigit(after[0])) || after[0] === "_"
          || (after[0] && "@/.-".includes(after[0]) && after[1] && isAlnum(after[1])))) continue;
      if (taken.some(([a, b]) => start < b && a < end) || !/^[\x00-\x7f]*$/.test(m[0])) continue;
      const lw = m[0].toLowerCase(), owns = src[end + 1] === "s" && !isAlnum(src[end + 2] || "");  // "my freind's"
      if (on(R, "dropped-g") && ((["'", "’"].includes(src[end]) && !owns && !/^.{4,}s$/.test(m[0]))  // dialect: "livin'", "talkin" is the writer's spelling
        || (m[0].length > 4 && m[0].endsWith("in") && !known(m[0]) && known(`${m[0]}g`) && [undefined, `${m[0]}g`].includes(listedFix(lw))))) continue;
      if (on(R, "names") && /^[A-Z]/.test(m[0]) && afterTitle(src.slice(0, start))) continue;
      const meant = twoCapitals(m[0], opensSentence(src.slice(0, start)));
      if (meant) { out.push({ start, end, replacement: meant }); continue; }
      const w = m[0].toLowerCase();
      const name = capitalized.has(w) && !(SP.has("listed_caps") && misspellings.has(w));  // SP listed_caps: a listed misspelling is no name
      if (seen.get(w) > 1 && on(R, "repeated-terms") && !(guard && !name)) continue;
      prose.push([m[0], start, end]);
      let c = candidates(m[0], k ? found[k - 1][0] : "", k + 1 < found.length ? found[k + 1][0] : "", 3, 2.0,
        context && ((options) => context(start, options)), rerank ? [src, start, end, last] : null, R, opensSentence(src.slice(0, start)));
      if (c && c.ask) c = c.finish(yield { sentences: c.ask, start });
      // A term or abbreviation the writer uses is left, unless the fix keeps its letters ("thats" -> "that's")
      if (c && c.sure && SP.size && !spSame(m[0], c.words[0]) && spLeave(m[0], R)) continue;
      if (c && c.sure) out.push({ start, end, replacement: NAME_OF.get(c.words[0]) || c.words[0] });  // "febuary": "February"
    }
    if (rerank && last) {
      for (const [word, start, end] of prose) {
        const right = found.find((m) => m.index >= end)?.[0] || "";  // the word after it
        const options = lookAlikes(word, right.toLowerCase(), opensSentence(src.slice(0, start)), R);
        if (!options.length) continue;
        const [read, at] = withEdits(src, taken, start);  // the sentence with its other fixes made: "hapened to your cra" says little about "cra"
        const p = yield { sentences: [word, ...options].map((x) => read.slice(0, at) + x + read.slice(at + end - start)), start: at };
        // asked whether or not the word has its fix by now: `batched` wants the same asks whatever the answers
        const best = out.some((e) => start < e.end && e.start < end) ? null : rereadPick(word, options, p);
        if (best) out.push({ start, end, replacement: best });
      }
      out.sort((a, b) => a.start - b.start);
    }
    return out;
  }

  // `src` with the edits [start, end, replacement] made, and where the character at `start`, outside them, is then.
  function withEdits(src, edits, start = 0) {
    let out = "", at = 0, to = start;
    for (const [a, b, next = src.slice(a, b)] of [...edits].sort((x, y) => x[0] - y[0])) {
      if (a < at) continue;
      out += src.slice(at, a) + next;
      at = b;
      if (b <= start) to = out.length + start - b;
    }
    return [out + src.slice(at), to];
  }

  function edits(src, taken, doc = null, guard = false, context = null, keep = null, R = undefined, last = true) {
    const run = walk(src, taken, doc, guard, context, !!(keep && BF.keep_rerank), R, last);
    let step = run.next();
    while (!step.done) step = run.next(keep(step.value.sentences, step.value.start));
    return step.value;
  }

  // Runs `walk(keep)` twice: first with a keep that only records the asks (and answers 0), then, after `batch(asks)` has answered them all in one
  // call (a list of answers, one per ask: [{sentences, start}]), with those answers. Which words a walk asks about does not depend on earlier
  // answers (only on the text and `taken`), so the second run asks the same things in the same order. A walk that asks nothing runs once.
  async function batched(batch, walk) {
    const asks = [];
    const first = await walk(async (sentences, start) => { asks.push({ sentences, start }); return sentences.map(() => 0); });
    if (!asks.length) return first;
    const answers = await batch(asks);
    if (answers.length !== asks.length) throw new Error(`the tagger answered ${answers.length} of ${asks.length} keep reads`);
    let next = 0;
    return walk(async (sentences, start) => {
      const a = asks[next];
      if (!a || a.start !== start || a.sentences.join("\n") !== sentences.join("\n")) throw new Error("the spelling walk asked a different keep read the second time");
      return answers[next++];
    });
  }

  // edits() with an async keep, for the engine's tagger reads. A keep with a `batch` (asks -> answers) reads all the sentence's unknown words
  // in one tagger batch (batched); one without answers word by word.
  async function editsAsync(src, taken, doc = null, guard = false, context = null, keep = null, R = undefined, last = true) {
    const drive = async (ask) => {
      const run = walk(src, taken, doc, guard, context, !!(ask && BF.keep_rerank), R, last);
      let step = run.next();
      while (!step.done) step = run.next(await ask(step.value.sentences, step.value.start));
      return step.value;
    };
    return keep && keep.batch && BF.keep_rerank ? batched(keep.batch, drive) : drive(keep);
  }

  return { load, candidates, irregular, keepEnding, opensSentence, edits, editsAsync, documentOf, soundKey, known, exact: (w) => words.has(w), isInformal: (w) => informal.has(w), count, pairCount, channelLogp, lexiconNear, lookAlikes, withEdits, nameNext, isName, isSlang: (w) => isListed("slang", w), isShort: (w) => isListed("short_words", w), listedFix, rereadPick, swapped, setRereadKnown: (on) => { rereadKnown = on; }, risky, isChat: (w) => chat.has(w), contextFor, osaWithin, keepsAffix, foreign, foreignText, spLeave, spSame, term, ownEnding, rerankTop, batched,
           flags: () => F, sp: () => SP, bf: () => BF, spForeignMin: () => spForeignMin };
})();
