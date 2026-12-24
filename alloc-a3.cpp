#include <new>
struct S { S(); ~S(); void *operator new(__SIZE_TYPE__); void operator delete(void *); };
S::S() {}
S::~S() {}
