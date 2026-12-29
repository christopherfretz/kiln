namespace acme {
inline int there() { return 3; }
inline int g() { return 4; }
}
int main() { return acme::there() + acme::g() - 7; }
