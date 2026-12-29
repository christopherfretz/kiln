namespace N { struct S; }
#include <typeinfo>
const std::type_info* g() { return &typeid(void(*)(N::S*)); }
