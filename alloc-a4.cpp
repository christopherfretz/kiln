#include <new>
struct S { virtual ~S(); void *operator new(__SIZE_TYPE__); void operator delete(void *); };
S::~S() {}
