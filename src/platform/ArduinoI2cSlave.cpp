#include <esp32-hal-i2c-slave.h>

#if SOC_I2C_SUPPORT_SLAVE
// The SDK only opens Wire as a controller. Its virtual begin(address) still
// references the slave driver. Satisfy those references before the linker
// searches libFrameworkArduino.a and fail closed on any future slave use.
__attribute__((weak)) esp_err_t i2cSlaveInit(uint8_t, int, int, uint16_t, uint32_t, size_t, size_t) {
  return ESP_ERR_NOT_SUPPORTED;
}

__attribute__((weak)) esp_err_t i2cSlaveAttachCallbacks(uint8_t, i2c_slave_request_cb_t, i2c_slave_receive_cb_t,
                                                        void*) {
  return ESP_ERR_NOT_SUPPORTED;
}

__attribute__((weak)) esp_err_t i2cSlaveDeinit(uint8_t) { return ESP_ERR_NOT_SUPPORTED; }

__attribute__((weak)) size_t i2cSlaveWrite(uint8_t, const uint8_t*, uint32_t, uint32_t) { return 0; }
#endif
