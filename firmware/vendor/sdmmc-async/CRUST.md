# Local changes to sdmmc-async

The source is the crates.io archive of sdmmc-async 0.3.2, SHA-256
`0fe602adafe0c7fe5cdc4a3490f3a8e0719f276c7b1be8671db86a1dac58c362`.
This copy includes the source, the two test helpers imported by the library,
the package manifest through its dependencies, README and both licences.
Line endings are LF. The import commit precedes the change to the time fields.

SdFat sets a default date on creation, preserves existing times on ordinary
writes and truncation, and handles renames differently on FAT and exFAT.
The upstream clock callback cannot express those rules. Keep this patch in
both the host tests and the image until the upstream interface supports them.
Compare with `firmware/card_cases.py` when updating.
