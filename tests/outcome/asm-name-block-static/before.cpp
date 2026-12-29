namespace legacy { int v = 3; }
int main() { static int r asm("prefix_Zvalue") = 4; return r; }
