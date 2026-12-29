-- A small shop. Products differ in how many reviews they have, so the same
-- query takes a different time for each, as in real life.
create table reviews (id bigserial primary key, product int not null, stars int not null, body text not null);
insert into reviews (product, stars, body)
  select p, 1 + (i * 7 + p) % 5, repeat(md5((p * 100000 + i)::text), 3)
  from generate_series(1, 200) p, generate_series(1, 1500 + (hashint4(p) & 8191)) i;
create index on reviews (product);
create table stock (product int primary key, left_over int not null);
insert into stock select p, 1000000000 from generate_series(1, 200) p;
create table orders (id bigserial primary key, product int not null, at timestamptz not null default now(), note text not null);
vacuum analyze;
