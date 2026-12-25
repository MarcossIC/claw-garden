## When to delegate reading

Work in the conversation by default, and write there every change that is understood, whatever its number of files.

- Decide or check something with one batch of at most 3 searches or reads, of bounded ranges and not of whole large files.
- When understanding the code needs more evidence than that, or more than about 5 lookups in a row, give that reading to one read-only subagent. Ask it for at most about 2,000 tokens of findings with `path:line`, check one of them yourself and do not read again what it mapped.
- Never delegate for the size of a task or its number of files alone.
