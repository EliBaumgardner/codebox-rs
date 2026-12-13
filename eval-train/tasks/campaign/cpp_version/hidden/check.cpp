#include "version.h"
#include "client.cpp"
#include <type_traits>
static_assert(std::is_same_v<decltype(api_version), const int>);
static_assert(api_version == 2);
const int* version_address();
int main() {
    return client_version() != 2 || version_address() != &api_version;
}
