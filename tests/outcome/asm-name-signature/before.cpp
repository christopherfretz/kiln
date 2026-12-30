namespace legacy { struct T {}; }
void consume(legacy::T, legacy::T) {}
void ref(legacy::T, legacy::T) asm("_Z7consumeN6legacy1TES0_");
int main() { ref({}, {}); }
