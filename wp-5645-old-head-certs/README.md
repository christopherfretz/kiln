# Old heads: certificates that hold on both sides of an edit that changes the answer

Six programs: three forms, each with a written template head and with a concept. Without and with `-DFLIP` the alias `A<...>` stands for another type, while its key line is the same and says `cert=1`. Each file has its command line and all key lines seen on main a48f1b596 in its first comment; levels 22 and 19 agree. Clang 19 and 22 and g++ 16.1 accept every program on both sides.

- `named-enum-*`: `sizeof(G) == 4` for an enumeration `G` named in the clause, whose underlying type comes from a specialization (WP-6056).
- `same-v-*`: `Same<V, int>` through the variable template `same_v`, specialized for a class (WP-6079). The satisfaction keys do change (`unsatisfied`); the line of the alias does not.
- `empty-v-*`: `!empty_v<V>` for a class whose base comes from a trait (WP-5834). The satisfaction keys change here too; the line of the alias does not.
