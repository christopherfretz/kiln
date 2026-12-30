namespace acme { namespace local { int g() { return 5; } } }
extern int ref() asm("_Z1fv");
int main() { return ref(); }
