#include "k.h"
int own() { return (new K)->key(); }
import m;
int K::key() { return 1; }
int main() { return own() == 1 && in() == 1 ? 0 : 1; }
