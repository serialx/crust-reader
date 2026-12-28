#pragma once
enum { SNTP_SYNC_STATUS_COMPLETED };
int sntp_get_sync_status();
void configTzTime(const char*, const char*, const char*);
