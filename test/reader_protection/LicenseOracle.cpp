#include <LcpLicense.h>
#include <Util.h>

#include <iostream>

int main() {
  using namespace freeink::content;
  std::string input;
  while (std::getline(std::cin, input)) {
    LcpLicense license;
    const bool valid = parseLcpLicense(input.data(), input.size(), &license);
    uint8_t output[32]{};
    const auto decoded = base64Decode(input.data(), input.size(), output, sizeof(output));
    std::cout.put(valid);
    if (valid) {
      for (const auto* field : {&license.provider, &license.hint}) {
        std::cout.put(field->size() >> 8);
        std::cout.put(field->size());
        std::cout << *field;
      }
    }
    std::cout.put(decoded);
    std::cout.write(reinterpret_cast<char*>(output), sizeof(output));
  }
}
