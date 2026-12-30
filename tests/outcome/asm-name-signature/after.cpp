namespace acme { struct T {}; }
void consume(acme::T, acme::T) {}
void ref(acme::T, acme::T) asm("_Z7consumeN6legacy1TES0_");
int main() { ref({}, {}); }
