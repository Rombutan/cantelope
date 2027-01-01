# What is the dispatcher?

One future goal of cantelope is to support multiple TableStore structures simaultaneously, for something like comparing files. Additionally, multiple data sources should be able to be combined and de-duplicated. For example, if you have a data connection over both UDP and TCP, you should be able to optionally combine them, deduplicating as you go.

Each instance of dispatcher will own one TableStore, and be able to have multiple data interfaces. It will expose a reference to its internal tablestore.

Special variants of dispatcher may exist, for instance, a special parquet dispatcher does not need to continously poll it's inputs since it just loads all its data all at once.
