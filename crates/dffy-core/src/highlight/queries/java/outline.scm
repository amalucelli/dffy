; Constructors, with their type as @container.

(class_declaration
  name: (identifier) @container
  body: (class_body
    (constructor_declaration name: (identifier) @name) @definition.method))

(record_declaration
  name: (identifier) @container
  body: (class_body [
    (constructor_declaration name: (identifier) @name) @definition.method
    (compact_constructor_declaration name: (identifier) @name) @definition.method
  ]))

(enum_declaration
  name: (identifier) @container
  body: (enum_body
    (enum_body_declarations
      (constructor_declaration name: (identifier) @name) @definition.method)))
