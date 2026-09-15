# AJIMEE-Bench derived benchmark data

`dataset.jsonl` and `provenance.jsonl` are derived from AJIMEE-Bench's
`JWTD_v2/v1/evaluation_items.json` at commit
`401666cd56d1a570c2021798b64b6da4396bfd45`.

- AJIMEE-Bench: https://github.com/azooKey/AJIMEE-Bench
- Original source: Japanese Wikipedia Typo Dataset v2
- License: [Creative Commons Attribution-ShareAlike 3.0](https://creativecommons.org/licenses/by-sa/3.0/)
- Changes: records are converted from one JSON array into the normalized matcha
  JSONL case schema. Original fields are retained in `provenance.jsonl`. The
  source revision, hashes, and transform version are recorded in `source.json`.
