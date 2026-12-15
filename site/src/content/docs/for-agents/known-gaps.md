---
title: Known gaps
description: What does not work yet, and where the truth about it lives.
---

This page is a map, not the truth itself. The truth is in the repository, and it is
written down in three places: the
[CSS support matrix](/sparklemotion/guides/css-support/) (what CSS the engine takes and
what it does not), the
[conformance report](https://github.com/greysquirr3l/sparklemotion/blob/main/docs/conformance.md)
(what each fixture does against Chrome, with pixel counts), and the
[issue list](https://github.com/greysquirr3l/sparklemotion/issues) (what is open).

## The engine is not a browser

There is no script execution, no navigation between documents, and no network. A document
loads what its own markup and stylesheet name, through a loader the host supplies. The
[threat model](https://github.com/greysquirr3l/sparklemotion/blob/main/docs/security.md) says
what that costs and what it does not cover.

## CSS support is a table, not a promise

The matrix lists every property the engine takes, what it does with it, and what it
ignores. Two thirds of the standard properties are parsed and applied; the rest are
parsed and dropped, with the reason in the table.

## The paint backend has its own limits

Filters, blend modes, masks and backdrop filters are drawn by a CPU rasteriser rather
than by GPUI, because GPUI cannot draw them. A group that needs one of those effects
becomes a rasterised part, which is slower and which GPUI's native path cannot match
exactly.

## The measured difference from Chrome

The conformance report is the honest account: every fixture that does not match Chrome
within its tolerance, with the number of pixels and the largest difference. The three CSS
guides are compared page by page, and the report in
[`docs/css-recipes.md`](https://github.com/greysquirr3l/sparklemotion/blob/main/docs/css-recipes.md)
says what is still different and why.
