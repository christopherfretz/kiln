# WP-5857: a constant evaluated again by the importer

`m` declares `v`, then a class object, an array and a scalar whose initializers ask `__builtin_constant_p(v)`.
At that point `v` has no definition in `m`, so 3 is the right value of all three. The importer defines `v`:
`after.cpp` after the import, `before.cpp` before it.

`./run.sh COMPILER [22|19]` prints the three values an importer, a user of the precompiled header and the text
read. Levels 22 and 19 give the same table (x86_64):

| File | main 391fc8439 | WP-5584 ad27657cc (built with WP-5687 on it) | WP-5804 a2df144da | clang 22 and 19 |
|---|---|---|---|---|
| text | 1 1 3 | 3 3 3 | 3 3 3 | 3 3 3 |
| PCH | 1 1 3 | 3 3 3 | 3 3 3 | 1 1 3 |
| module file, `v` after the import | 1 1 3 | 3 3 3 | 3 3 3 | 1 1 3 |
| declaration image, `v` after the import | 1 1 3 | **1 1 3** | **1 1 3** | |
| module file, `v` before the import | 1 1 1 | **1 1 1** | **1 1 1** | 1 1 3 |
| declaration image, `v` before the import | 1 1 1 | **1 1 1** | **1 1 1** | |

(class, array, scalar)

- **`v` after the import:** main has the wrong class and array in every kind of file. WP-5584 corrects all but the
  declaration image, which does not hold the value of a class or array constant.
- **`v` before the import:** the scalar is wrong too, and in an ordinary module file, without any image option. It is so
  on main and nothing here changes it. With the image options the image is not used (`-v`: "replayed 'm': its image
  declares 'v', already seen").
