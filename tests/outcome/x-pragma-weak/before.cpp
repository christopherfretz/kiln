extern "C" void before() {}
extern "C" void after();
extern "C" void after() {}
extern "C" void unused();
extern "C" void used();
void call() { used(); }
