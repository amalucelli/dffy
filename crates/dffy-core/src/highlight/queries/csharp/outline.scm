; Constructors, with their type as @container.

(class_declaration
  name: (identifier) @container
  body: (declaration_list
    (constructor_declaration name: (identifier) @name) @definition.method))

(struct_declaration
  name: (identifier) @container
  body: (declaration_list
    (constructor_declaration name: (identifier) @name) @definition.method))

(record_declaration
  name: (identifier) @container
  body: (declaration_list
    (constructor_declaration name: (identifier) @name) @definition.method))
