struct S { int size; };
S s = {7};
_Atomic(S *) p = &s;
int main() { return (*p).size - 7; }
