namespace __attribute__((visibility("default"))) N { struct S; }
#include <typeinfo>
const std::type_info* g() { return &typeid(void(*)(N::S*)); }
