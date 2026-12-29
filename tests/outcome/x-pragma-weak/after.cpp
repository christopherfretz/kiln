#pragma weak before
extern "C" void before() {}
extern "C" void after();
extern "C" void after() {}
extern "C" void unused();
extern "C" void used();
void call() { used(); }
#pragma weak after
#pragma weak unused
#pragma weak used
