// The importer asks for call<E>, which the module asks for only through outer<E>.
import m;
int main() { return in() == 1 && call(mk()) == 1 ? 0 : 1; }
