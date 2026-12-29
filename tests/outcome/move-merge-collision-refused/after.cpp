namespace acme { inline int g() { return 3; } }
int main() { return acme::g() + acme::g() - 7; }
