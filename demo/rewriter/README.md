---
title: Rewriter
emoji: ✏️
colorFrom: yellow
colorTo: blue
sdk: static
app_file: index.html
license: apache-2.0
short_description: Try Nitpicky's rewriter on your own text
custom_headers:
  cross-origin-embedder-policy: require-corp
  cross-origin-opener-policy: same-origin
  cross-origin-resource-policy: cross-origin
models:
  - nitpicky-app/rewriter-2b
---

# Nitpicky rewriter demo

One page to try [Nitpicky](https://github.com/nitpicky-app/nitpicky)'s default rewriter, the 2B. It checks a rewrite for names, numbers, negation and overused AI phrases, as the apps do. The apps also look for new grammar mistakes.

The model runs in your browser with [wllama](https://github.com/ngxson/wllama), so your text isn't sent anywhere. It is a 2 GB download, once.

The code is in Nitpicky's repository, under [`demo/`](https://github.com/nitpicky-app/nitpicky/tree/main/demo) (Apache 2.0). The rewriter's weights are CC BY-SA 4.0, and wllama is MIT.
