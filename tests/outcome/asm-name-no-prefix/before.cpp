namespace legacy { int v = 1; }
int ref() asm("plain6legacy");
int main() { return ref(); }
