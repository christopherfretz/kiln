int g(){ const int v=__builtin_is_constant_evaluated()? *(int*)0 : 9; return v; } int main(){ return g(); }
