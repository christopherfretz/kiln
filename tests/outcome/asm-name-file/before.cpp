namespace legacy { int v = 3; }
extern "C" int alias_v;
asm(".globl alias_v\n.set alias_v, _ZN6legacy1vE\n");
int main() { return alias_v; }
