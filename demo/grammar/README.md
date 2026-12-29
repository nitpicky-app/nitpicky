---
title: Grammar
emoji: ✍️
colorFrom: blue
colorTo: yellow
sdk: static
app_file: index.html
license: apache-2.0
short_description: Try Nitpicky's Light, Standard and Thorough models
custom_headers:
  cross-origin-embedder-policy: require-corp
  cross-origin-opener-policy: same-origin
  cross-origin-resource-policy: cross-origin
models:
  - nitpicky-app/grammar-light
  - nitpicky-app/grammar-standard
  - nitpicky-app/grammar-thorough
---

# Nitpicky grammar demo

One page to try three of [Nitpicky](https://github.com/nitpicky-app/nitpicky)'s grammar models, with the checking engine of its browser extension. The fourth, the 12B, is too large for a browser.

The model runs in your browser, so your text isn't sent anywhere. Its files are downloaded once.

The code is in Nitpicky's repository, under [`demo/`](https://github.com/nitpicky-app/nitpicky/tree/main/demo) (Apache 2.0). [onnxruntime-web](https://github.com/microsoft/onnxruntime), which runs the models, is MIT. The models are for non-commercial use only (CC BY-NC-SA 4.0).
