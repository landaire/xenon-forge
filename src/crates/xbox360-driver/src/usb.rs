//! USB drivers.
//!
//! A type that implements [`Driver`] is a driver for the interfaces of USB
//! devices. [`usb::driver!`](driver!) defines what the kernel needs of it.
//!
//! # Lifetimes
//!
//! - The kernel and the controller write to blocks in a static: close
//!   requests, transfers and the driver object. The buffers of the transfers
//!   are in physical memory that is never freed. [`Endpoint`] and
//!   [`Transfer`] are handles to blocks. They have one owner and can be moved.
//! - A transfer that runs has no handle, so nothing can reach its buffer
//!   until [`Driver::completed`] gets it back.
//! - Dropping a handle never waits. The kernel closes the endpoint and then
//!   gives the block back.
//! - After the removal of a device its endpoints are closed, then its
//!   [`Driver::Device`] is dropped, then the kernel gets the device back.
//! - A handle that the driver keeps longer, or forgets, does no harm but that
//!   its device's place is not used again before the handle is dropped.
//! - A handle has the type of its driver, so those of two drivers in a module
//!   do not mix. The kernel gives a transfer back to the driver that it
//!   belongs to, and only that one knows the device and the buffer.
//!
//! # Time and other threads
//!
//! All routines of a driver run one at a time, so its state needs no lock.
//! These come in the same order:
//!
//! - A [`Timer`] belongs to a device. It calls [`Driver::expired`].
//! - A [`Mailbox`] takes small messages from every thread, for
//!   [`Receiver::received`].
//! - An [`Outlet`] takes data for an endpoint from every thread, such as the
//!   frames of a network. It is copied once, into the buffer that the
//!   controller reads.
//!
//! Who posts or sends never waits. It gets an error when no device is there
//! or everything is full. `Ok` means accepted, not done: what waits when the
//! device goes is dropped.
//!
//! # Misuse that does not compile
//!
//! The descriptors are gone after the offer:
//!
//! ```compile_fail,E0505
//! # use xbox360_driver::usb::Driver;
//! # use xbox360_driver::usb::In;
//! # use xbox360_driver::usb::Offer;
//! # use xbox360_driver::usb::TransferType;
//! fn add<D: Driver>(offer: Offer<'_, D>, device: D::Device) {
//!     let input = offer.endpoint::<In>(TransferType::Interrupt, 0).unwrap();
//!     offer.accept(device);
//!     input.address();
//! }
//! ```
//!
//! An offer is answered once, and cannot be kept to be answered later:
//!
//! ```compile_fail,E0382
//! # use xbox360_driver::usb::Driver;
//! # use xbox360_driver::usb::Offer;
//! fn add<D: Driver>(offer: Offer<'_, D>, first: D::Device, second: D::Device) {
//!     offer.accept(first);
//!     offer.accept(second);
//! }
//! ```
//!
//! ```compile_fail
//! # use xbox360_driver::usb::Driver;
//! # use xbox360_driver::usb::Offer;
//! fn add<D: Driver>(kept: &mut Option<Offer<'static, D>>, offer: Offer<'_, D>) {
//!     *kept = Some(offer);
//! }
//! ```
//!
//! The buffer of a transfer cannot be touched while it runs, not even
//! through a reference from before, and a transfer cannot be started twice:
//!
//! ```compile_fail,E0382
//! # use xbox360_driver::usb::Driver;
//! # use xbox360_driver::usb::Endpoint;
//! # use xbox360_driver::usb::In;
//! # use xbox360_driver::usb::Transfer;
//! fn read<D: Driver>(input: &Endpoint<D, In>, transfer: Transfer<D>) {
//!     input.read(transfer);
//!     transfer.data();
//! }
//! ```
//!
//! ```compile_fail,E0505
//! # use xbox360_driver::usb::Driver;
//! # use xbox360_driver::usb::Endpoint;
//! # use xbox360_driver::usb::In;
//! # use xbox360_driver::usb::Transfer;
//! fn read<D: Driver>(input: &Endpoint<D, In>, transfer: Transfer<D>) {
//!     let data = transfer.data();
//!     input.read(transfer);
//!     assert_eq!(data[0], 0);
//! }
//! ```
//!
//! ```compile_fail,E0382
//! # use xbox360_driver::usb::Driver;
//! # use xbox360_driver::usb::Endpoint;
//! # use xbox360_driver::usb::In;
//! # use xbox360_driver::usb::Transfer;
//! fn read<D: Driver>(input: &Endpoint<D, In>, transfer: Transfer<D>) {
//!     input.read(transfer);
//!     input.read(transfer);
//! }
//! ```
//!
//! Endpoints and transfers of two drivers do not mix:
//!
//! ```compile_fail,E0308
//! # use xbox360_driver::usb::Driver;
//! # use xbox360_driver::usb::Endpoint;
//! # use xbox360_driver::usb::In;
//! # use xbox360_driver::usb::Transfer;
//! fn read<A: Driver, B: Driver>(input: &Endpoint<A, In>, transfer: Transfer<B>) {
//!     input.read_packet(transfer);
//! }
//! ```
//!
//! ```compile_fail,E0308
//! # use xbox360_driver::usb::Connection;
//! # use xbox360_driver::usb::Driver;
//! # use xbox360_driver::usb::Request;
//! # use xbox360_driver::usb::Transfer;
//! fn ask<A: Driver, B: Driver>(device: &Connection<'_, A>, transfer: Transfer<B>, ask: Request) {
//!     let _ = device.request(transfer, ask);
//! }
//! ```
//!
//! An endpoint has one direction and one owner:
//!
//! ```compile_fail,E0599
//! # use xbox360_driver::usb::Driver;
//! # use xbox360_driver::usb::Endpoint;
//! # use xbox360_driver::usb::In;
//! # use xbox360_driver::usb::Transfer;
//! fn write<D: Driver>(input: &Endpoint<D, In>, transfer: Transfer<D>) {
//!     input.write(transfer);
//! }
//! ```
//!
//! ```compile_fail,E0308
//! # use xbox360_driver::usb::Driver;
//! # use xbox360_driver::usb::Endpoint;
//! # use xbox360_driver::usb::In;
//! fn share<D: Driver>(input: &Endpoint<D, In>) -> Endpoint<D, In> {
//!     input.clone()
//! }
//! ```
//!
//! Handles stay in the routines of the driver, on hardware thread 2:
//!
//! ```compile_fail,E0277
//! # use xbox360_driver::usb::Driver;
//! # use xbox360_driver::usb::Transfer;
//! fn send<D: Driver>(transfer: Transfer<D>) {
//!     std::thread::spawn(move || drop(transfer));
//! }
//! ```
//!
//! An open mailbox is closed there too, and a message is one that may go to
//! another thread:
//!
//! ```compile_fail,E0277
//! # use xbox360_driver::usb::DriverStatic;
//! # use xbox360_driver::usb::OpenMailbox;
//! # use xbox360_driver::usb::Receiver;
//! fn close<D: Receiver<u32> + DriverStatic>(mailbox: OpenMailbox<D, u32, 4>) {
//!     std::thread::spawn(move || drop(mailbox));
//! }
//! ```
//!
//! ```compile_fail,E0599
//! # use xbox360_driver::usb::DriverStatic;
//! # use xbox360_driver::usb::Mailbox;
//! # use xbox360_driver::usb::Receiver;
//! fn post<D>(mailbox: &'static Mailbox<D, *mut u8, 4>, address: *mut u8)
//! where
//!     D: Receiver<*mut u8> + DriverStatic,
//! {
//!     let _ = mailbox.post(address);
//! }
//! ```
//!
//! The device is given back after the routine, so no reference to it stays:
//!
//! ```compile_fail
//! # use xbox360_driver::usb::Connection;
//! # use xbox360_driver::usb::Driver;
//! fn completed<D: Driver>(kept: &mut Option<&'static D::Device>, device: &mut Connection<'_, D>) {
//!     *kept = Some(device);
//! }
//! ```
//!
//! What the kernel has the address of cannot be moved out of its place:
//!
//! ```compile_fail,E0277
//! # use std::pin::Pin;
//! # use xbox360_driver::usb::Driver;
//! # use xbox360_driver::usb::Storage;
//! fn exchange<D: Driver>(
//!     first: Pin<&mut Storage<D, 1, 1, 1, 0, 0>>,
//!     second: Pin<&mut Storage<D, 1, 1, 1, 0, 0>>,
//! ) {
//!     std::mem::swap(first.get_mut(), second.get_mut());
//! }
//! ```

mod block;
mod code;
mod deferred;
pub(crate) mod descriptor;
mod device;
mod driver;
mod handle;
mod mailbox;
mod outlet;
#[doc(hidden)]
pub mod raw;
mod timer;

#[doc(hidden)]
pub use self::block::Link;
pub use self::code::AlternateSetting;
pub use self::code::ClassCode;
pub use self::code::DeviceRelease;
pub use self::code::Direction;
pub use self::code::EndpointAddress;
pub use self::code::In;
pub use self::code::InterfaceNumber;
pub use self::code::Interval;
pub use self::code::LittleEndian16;
pub use self::code::Out;
pub use self::code::PacketSize;
pub use self::code::ProductId;
pub use self::code::ProtocolCode;
pub use self::code::RequestCode;
pub use self::code::SubclassCode;
pub use self::code::TransferType;
pub use self::code::VendorId;
pub use self::descriptor::AnyEndpointDescriptor;
pub use self::descriptor::Descriptor;
pub use self::descriptor::Descriptors;
pub use self::descriptor::DeviceDescriptor;
pub use self::descriptor::EndpointDescriptor;
pub use self::descriptor::InterfaceDescriptor;
pub use self::descriptor::descriptors;
pub use self::device::Connection;
pub use self::device::Offer;
pub use self::device::OpenError;
pub use self::device::Recipient;
pub use self::device::Request;
pub use self::device::RequestKind;
pub use self::driver::Driver;
#[doc(hidden)]
pub use self::driver::DriverStatic;
#[doc(hidden)]
pub use self::driver::Entries;
pub use self::driver::Limits;
#[doc(hidden)]
pub use self::driver::PreparedDriver;
#[doc(hidden)]
pub use self::driver::Storage;
pub use self::handle::Endpoint;
pub use self::handle::Input;
pub use self::handle::NotStarted;
pub use self::handle::Output;
pub use self::handle::Reason;
pub use self::handle::TooLong;
pub use self::handle::Transfer;
pub use self::mailbox::Mailbox;
pub use self::mailbox::OpenMailbox;
pub use self::mailbox::PostError;
pub use self::mailbox::Receiver;
pub use self::outlet::NotOpened;
pub use self::outlet::OpenOutlet;
pub use self::outlet::Outlet;
pub use self::outlet::OutletReason;
pub use self::outlet::SendError;
pub use self::outlet::Sender;
pub use self::timer::Timer;
pub use self::timer::TimerId;

pub use crate::usb_driver as driver;
pub use crate::usb_mailbox as mailbox;
pub use crate::usb_outlet as outlet;

// The kernel or the controller has the address of each.
crate::__assert_not_unpin!(
    self::raw::DriverObject,
    self::block::Link,
    self::block::EndpointBlock,
    self::block::TransferBlock,
    self::timer::TimerBlock,
);
