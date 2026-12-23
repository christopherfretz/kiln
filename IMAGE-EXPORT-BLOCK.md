# A partial specialization in another export block than its template: the module gets no declaration image

**Fault.** Kiln writes the declaration image, then its own reader's check refuses it, and the whole module file is written without an image. Same at `-fclang-compat=22` and `19`; main 391fc8439; clang 22, clang 19 and g++ 16.1 accept the program.

    export module m;
    template <class T> struct C;
    export { template <class T> struct C<T *> {}; }

Command: `kiln++ -std=c++20 -v -fkiln-bmi-image --precompile class.cppm -o m.pcm`

Message (only with `-v`): `note: wrote module file 'm.pcm' as kind 1: no constant result to carry (no declaration image: an internal image inconsistency)`. With constants to carry it says `as kind 2, carrying 2 constant results (no declaration image: an internal image inconsistency)`.

**When.** The partial specialization is written directly in an export declaration or a linkage specification that is not the one its template is in:

| program | image |
|---|---|
| `class.cppm`, `variable.cppm`, `member-template.cppm` (template not exported, partial specialization in `export { }`) | refused |
| `two-export-blocks.cppm` (each in its own block) | refused |
| `linkage-block.cppm` (partial specialization in `extern "C++" { }`) | refused |
| `each-exported.cppm` (`export` on both, inside a namespace; clang accepts, g++ 16.1 rejects this form for a class) | refused |
| `control-one-block.cppm` (both in one block) | carried |
| `control-carried.cppm` (partial specialization at global scope without `export`) | carried |
| the two in two `export namespace N { }` blocks; explicit specializations with `export` | carried |

**Where** (line numbers of 391fc8439).
- Raised: `crates/kiln_sema/src/bmi_image.rs:6862`, `take_module_image`: `decode` of the bytes just written fails.
- The check that fails (from a debugger, for the class and the variable form): `validate_class_specs`, `crates/kiln_sema/src/bmi_image/classtempl.rs:872`, inner message "bad class template specialization". It accepts as lexical context: the same as the template's, the translation unit, or a `Payload::Namespace` record.
- The writer stores the export block's or linkage specification's record there (`bmi_image.rs:5055`), which is a `Payload::Export`. So writer and check disagree. Reading, not tried: the check has to accept `Payload::Export`, and the scope expected of the parameters just below it and the importer's side have to be looked at too.
- `-fkiln-bmi-image-census` counts such a module as "4 carried, 0 not", so the census does not show this loss.

**What the user loses.** Time only, as far as tested. The image is behind `-fkiln-bmi-image`, off by default. Without it the importer reads the module's source again. `import-m.cppm` + `import-use.cpp` (class and variable partial specializations, imported, linked and run) print `1 2 2 3 4` with and without the switch, at both levels, the same as when the image is carried. One such partial specialization drops the image of the WHOLE module, not of one declaration. The time was not measured.
