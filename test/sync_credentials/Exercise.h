#pragma once
#include <PersistableStore.h>

#include <string>

struct Snapshot {
  std::string loaded, edited, derived, basic, base;
  int migrations;
  bool operator==(const Snapshot&) const = default;
};
Snapshot reference(const std::string&, const std::string&);

template <class Account>
Snapshot exercise(Account& account, const std::string& input, const std::string& edit) {
  fake::resaves = 0;
  if (!wire_test::read(account.getFilePath(), input, [&](auto& doc) { return account.fromJson(doc); })) std::abort();
  account.saveToFile();
  auto loaded = fake::persisted;
  account.setCredentials(edit, edit);
  account.setCustomHeader(1, edit, edit);
  account.saveToFile();
  return {
      loaded,       fake::persisted, account.getMd5Password(), account.getBasicAuthorization(), account.getBaseUrl(),
      fake::resaves};
}
