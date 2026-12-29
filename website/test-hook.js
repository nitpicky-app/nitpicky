// Loads the page tests only when the address asks for them (?test, ?test&noext). Never for any other query: shared links carry
// ?fbclid=, ?utm_source= and the like, and a visitor must never get the test run on their page.
const hook = document.currentScript;
if (new URLSearchParams(location.search).has("test")) document.write(`<script src="${hook.dataset.test}"><\/script>`);
